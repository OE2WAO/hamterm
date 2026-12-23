//! OpenBCM-Dialekt: Befehle bilden und Ausgaben der Box zerlegen (reine
//! Funktionen auf bereits dekodiertem Text mit `\n` als Zeilenende).

/// Bereichsangabe für `D`, `R`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Range {
    /// `-K`: die letzten K.
    Last(u32),
    /// `N-`: ab N.
    From(i64),
    /// `N-M`.
    Span(i64, i64),
    /// `N`.
    One(i64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntry {
    pub number: i64,
    pub mark: char,
    pub from: String,
    pub to: Option<String>,
    pub date: (u32, u32, u32),
    pub time: Option<(u32, u32)>,
    pub lines: u32,
    pub at: String,
    pub subject: String,
}

/// Listentitel einer Binärmail (`(BIN) …`): `R` startet an der Box eine
/// DIDADIT-Übertragung statt Text zu liefern.
pub fn is_binary_title(subject: &str) -> bool {
    subject
        .trim_start()
        .get(..5)
        .is_some_and(|p| p.eq_ignore_ascii_case("(BIN)"))
}

/// Titel ohne vorangestelltes `(BIN)` der Box-Liste.
pub fn strip_binary_title(subject: &str) -> &str {
    if is_binary_title(subject) {
        subject.trim_start()[5..].trim_start()
    } else {
        subject
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DirResult {
    Entries { dir: String, entries: Vec<DirEntry> },
    Empty,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadMail {
    pub number_hint: Option<i64>,
    pub from: String,
    pub to: String,
    pub at: String,
    pub date_ms: Option<i64>,
    pub lines: u32,
    pub bytes: u32,
    pub bid: String,
    pub bulletin: bool,
    pub subject: String,
    pub header_lines: Vec<String>,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendOutcome {
    Stored { number: i64 },
    Rejected(String),
    Unclear,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EraseOutcome {
    Erased,
    NotFound,
    Denied(String),
}

/// Zeilen eines Textes (`\n`), ohne Zeilenende.
fn text_lines(text: &str) -> Vec<&str> {
    text.split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect()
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

/// Prompt `<Präfix>(<Verzeichnis>)-->` am Pufferende (nach dem letzten `\n`).
pub fn prompt_dir(buf: &str) -> Option<String> {
    let last = buf.rsplit('\n').next().unwrap_or("");
    let inner = last.strip_suffix(")-->")?;
    let open = inner.rfind('(')?;
    let dir = inner[open + 1..].trim();
    if dir.is_empty() {
        None
    } else {
        Some(dir.to_string())
    }
}

/// Betreff-Abfrage (`Titel >` / `Subject >`) am Pufferende.
pub fn title_prompt(buf: &str) -> bool {
    let t = buf.trim_end_matches(' ');
    t.ends_with("Titel >") || t.ends_with("Subject >")
}

/// Aufforderung zur Texteingabe: vollständige Zeile `Beenden mit NNNN …:` bzw.
/// `Ending with NNNN …:`.
pub fn text_prompt(buf: &str) -> bool {
    text_lines(buf).iter().any(|l| {
        (l.starts_with("Beenden mit NNNN") || l.starts_with("Ending with NNNN"))
            && l.trim_end().ends_with(':')
    })
}

/// `dd.mm.yy` -> (Tag, Monat, Jahr 20yy).
fn parse_date(w: &str) -> Option<(u32, u32, u32)> {
    let mut it = w.split('.');
    let d: u32 = it.next()?.parse().ok()?;
    let m: u32 = it.next()?.parse().ok()?;
    let y: u32 = it.next()?.parse().ok()?;
    if it.next().is_some() || !(1..=31).contains(&d) || !(1..=12).contains(&m) || y > 99 {
        return None;
    }
    Some((d, m, 2000 + y))
}

/// `hh:mm` (optional mit `z`).
fn parse_time(w: &str) -> Option<(u32, u32)> {
    let w = w.strip_suffix('z').unwrap_or(w);
    let (h, m) = w.split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some((h, m))
}

/// Eine Zeile des Verzeichnisses (`D`): Nummer+Marke, Absender, optional
/// `> Ziel`, Datum, optional Uhrzeit, Zeilen, `#Lifetime`, `@Zielbox`, Titel.
fn parse_dir_line(line: &str) -> Option<DirEntry> {
    let (first, rest) = next_word(line)?;
    let digits = first.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    let number: i64 = first[..digits].parse().ok()?;
    let mut marks = first[digits..].chars();
    let mark = marks.next().unwrap_or(' ');
    if marks.next().is_some() {
        return None;
    }
    let (from, rest) = next_word(rest)?;
    let (mut to, mut rest) = (None, rest);
    let (mut w, mut r) = next_word(rest)?;
    if w == ">" {
        let (t, r2) = next_word(r)?;
        to = Some(t.to_string());
        rest = r2;
        (w, r) = next_word(rest)?;
    }
    let date = parse_date(w)?;
    rest = r;
    let mut time = None;
    let (mut w, mut r) = next_word(rest)?;
    if w.contains(':') {
        time = Some(parse_time(w)?);
        (w, r) = next_word(r)?;
    }
    let lines: u32 = w.parse().ok()?;
    rest = r;
    // optionale `#Lifetime`, dann `@Zielbox`
    let mut at = String::new();
    let mut subject = rest;
    if let Some((w, r)) = next_word(subject) {
        if w.starts_with('#') {
            subject = r;
        }
    }
    if let Some((w, r)) = next_word(subject) {
        if let Some(b) = w.strip_prefix('@') {
            if b.is_empty() {
                if let Some((b2, r2)) = next_word(r) {
                    at = b2.to_string();
                    subject = r2;
                }
            } else {
                at = b.to_string();
                subject = r;
            }
        }
    }
    Some(DirEntry {
        number,
        mark,
        from: from.to_string(),
        to,
        date,
        time,
        lines,
        at,
        subject: subject.trim().to_string(),
    })
}

/// Zerlegt die Ausgabe von `D`/`L`.
pub fn parse_dir(text: &str) -> DirResult {
    let mut dir = None;
    let mut entries = Vec::new();
    for line in text_lines(text) {
        let t = line.trim();
        if let Some(h) = t
            .strip_prefix("Inhaltsverzeichnis fuer ")
            .or_else(|| t.strip_prefix("Directory of "))
        {
            let name = h.split_whitespace().next().unwrap_or("");
            dir = Some(name.trim_end_matches(':').to_string());
        } else if prompt_dir(line).is_some() {
            continue;
        } else if let Some(e) = parse_dir_line(line) {
            entries.push(e);
        }
    }
    if dir.is_some() || !entries.is_empty() {
        return DirResult::Entries {
            dir: dir.unwrap_or_default(),
            entries,
        };
    }
    let all = text;
    if all.contains("ist kein Verzeichnis eingerichtet") || all.contains(" is unknown.") {
        DirResult::Unknown
    } else if all.contains("ist keine Nachricht gespeichert")
        || all.contains("ist keine ungelesene Nachricht gespeichert")
        || all.contains("No messages found for ")
        || all.contains("No unread messages found for ")
        || all.contains("Keine Nachricht gefunden")
        || all.contains("No such message found")
        || all.contains("No message found")
    {
        DirResult::Empty
    } else {
        DirResult::Unknown
    }
}

/// Liste des eigenen Fachs (`D <eigenes Rufzeichen> …`). Das Fach gibt es
/// immer; den Hinweis „keine Nachricht“ formuliert die Box aber je nach
/// eingestellter Sprache anders. Deshalb gilt jede Antwort ohne Listenzeilen
/// als leer, nicht nur die bekannten deutschen und englischen Texte. Nicht
/// lesbar ist sie nur, wenn Zeilen mit einer Nummer am Anfang dastehen, die
/// sich nicht als Listenzeile lesen lassen (anderes Listenformat).
pub fn parse_dir_personal(text: &str) -> DirResult {
    match parse_dir(text) {
        DirResult::Unknown if !has_unread_list_line(text) => DirResult::Empty,
        r => r,
    }
}

/// Eine Zeile, die wie eine Listenzeile beginnt (Nummer), aber keine ist.
fn has_unread_list_line(text: &str) -> bool {
    text_lines(text).iter().any(|l| {
        prompt_dir(l).is_none()
            && l.trim_start().starts_with(|c: char| c.is_ascii_digit())
            && parse_dir_line(l).is_none()
    })
}

/// Tage seit 1970-01-01 (proleptisch gregorianisch).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Kopfzeile 1 einer gelesenen Mail:
/// `<from> > <to> dd.mm.yy hh:mmz N Lines N Bytes [#N] [(N)] [@ <box>]`.
struct Head1 {
    from: String,
    to: String,
    at: String,
    date_ms: i64,
    lines: u32,
    bytes: u32,
}

fn parse_head1(line: &str) -> Option<Head1> {
    let (from, r) = next_word(line)?;
    let (gt, r) = next_word(r)?;
    if gt != ">" {
        return None;
    }
    let (to, r) = next_word(r)?;
    let (date, r) = next_word(r)?;
    let (d, m, y) = parse_date(date)?;
    let (time, r) = next_word(r)?;
    let (hh, mm) = parse_time(time)?;
    let (lines, r) = next_word(r)?;
    let lines: u32 = lines.parse().ok()?;
    let (w, r) = next_word(r)?;
    if w != "Lines" {
        return None;
    }
    let (bytes, r) = next_word(r)?;
    let bytes: u32 = bytes.parse().ok()?;
    let (w, r) = next_word(r)?;
    if w != "Bytes" && w != "kBytes" {
        return None;
    }
    // Rest: `#999 (0) @ Box`; Zielbox hinter dem `@`.
    let mut at = String::new();
    let mut words = r;
    while let Some((w, rest)) = next_word(words) {
        if let Some(b) = w.strip_prefix('@') {
            if b.is_empty() {
                at = next_word(rest)
                    .map(|(b, _)| b.to_string())
                    .unwrap_or_default();
            } else {
                at = b.to_string();
            }
            break;
        }
        words = rest;
    }
    let days = days_from_civil(i64::from(y), i64::from(m), i64::from(d));
    let secs = days * 86_400 + i64::from(hh) * 3600 + i64::from(mm) * 60;
    Some(Head1 {
        from: from.to_string(),
        to: to.to_string(),
        at,
        date_ms: secs * 1000,
        lines,
        bytes,
    })
}

fn is_separator(line: &str) -> bool {
    line.len() == 79 && line.bytes().all(|b| b == b'-')
}

/// Kopfzeilen, die zum Block nach der ersten Leerzeile gehören.
fn is_second_block(line: &str) -> bool {
    ["Sent:", "From:", "To:", "Date:", "Reply-To:", "X-"]
        .iter()
        .any(|p| line.starts_with(p))
}

fn is_first_block(line: &str) -> bool {
    ["MID :", "BID :", "Read:", "Subj:", "Path:"]
        .iter()
        .any(|p| line.starts_with(p))
}

fn parse_one_mail(seg: &[&str]) -> Option<ReadMail> {
    let start = seg.iter().position(|l| !l.trim().is_empty())?;
    let head = parse_head1(seg[start])?;
    let mut header_lines = Vec::new();
    let (mut bid, mut bulletin, mut subject) = (String::new(), false, String::new());
    let mut i = start + 1;
    let mut second = false;
    let mut in_path = false;
    while i < seg.len() {
        let l = seg[i];
        if l.trim().is_empty() {
            let next = seg.get(i + 1).copied().unwrap_or("");
            if !second && is_second_block(next) {
                i += 1;
                continue;
            }
            i += 1; // Leerzeile beendet den Kopf
            break;
        }
        if is_second_block(l) {
            second = true;
            in_path = false;
        } else if is_first_block(l) {
            in_path = l.starts_with("Path:");
            if let Some(v) = l.strip_prefix("MID :") {
                bid = v.trim().to_string();
            } else if let Some(v) = l.strip_prefix("BID :") {
                bid = v.trim().to_string();
                bulletin = true;
            } else if let Some(v) = l.strip_prefix("Subj:") {
                subject = v.trim().to_string();
            }
        } else if in_path && l.starts_with(' ') {
            // Fortsetzung der Path-Zeile
        } else {
            break; // Text ohne Leerzeile
        }
        header_lines.push(l.to_string());
        i += 1;
    }
    let mut body: Vec<&str> = seg[i..].to_vec();
    if body.last().is_some_and(|l| l.trim().is_empty()) {
        body.pop();
    }
    Some(ReadMail {
        number_hint: None,
        from: head.from,
        to: head.to,
        at: head.at,
        date_ms: Some(head.date_ms),
        lines: head.lines,
        bytes: head.bytes,
        bid,
        bulletin,
        subject,
        header_lines,
        body: body.join("\n"),
    })
}

/// Zerlegt die Ausgabe von `R` in einzelne Mails. Getrennt wird nur an einer
/// Zeile aus 79 `-`, auf die eine gültige Kopfzeile 1 folgt.
pub fn parse_read(text: &str) -> Vec<ReadMail> {
    let mut lines = text_lines(text);
    if lines.last().is_some_and(|l| prompt_dir(l).is_some()) {
        lines.pop();
    }
    if lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop(); // Rest nach dem letzten Zeilenende
    }
    let mut cuts = vec![];
    for (i, l) in lines.iter().enumerate() {
        if !is_separator(l) {
            continue;
        }
        let next = lines[i + 1..].iter().find(|l| !l.trim().is_empty());
        if next.is_some_and(|n| parse_head1(n).is_some()) {
            cuts.push(i);
        }
    }
    let mut out = Vec::new();
    let mut from = 0;
    for c in cuts.into_iter().chain(std::iter::once(lines.len())) {
        if let Some(m) = parse_one_mail(&lines[from..c]) {
            out.push(m);
        }
        from = c + 1;
    }
    out
}

/// Antwort auf `R` für genau eine Mail: nicht an Trennlinien zerlegen – eine
/// Trennlinie mit Kopfzeile darunter gehört dann zum Text dieser Mail.
pub fn parse_read_single(text: &str) -> Option<ReadMail> {
    let mut lines = text_lines(text);
    if lines.last().is_some_and(|l| prompt_dir(l).is_some()) {
        lines.pop();
    }
    if lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    parse_one_mail(&lines)
}

/// Text einer per `R` geholten Binärmail: alles vor „Starte DIDADIT-Download“
/// bzw. vor der AutoBIN-Kopfzeile `#BIN#…` (danach folgen nur Ankündigung
/// und Erfolgsmeldung der Übertragung), ohne Leerzeilen am Ende.
pub fn binary_mail_text(body: &str) -> String {
    let mut lines: Vec<&str> = Vec::new();
    for l in body.split('\n') {
        let t = l.trim();
        if t.starts_with("Starte DIDADIT")
            || t == "#DIDADIT#"
            || t.starts_with("DIDADIT-TX")
            || crate::transfer::autobin::BinHeader::parse(t).is_some()
        {
            break;
        }
        lines.push(l);
    }
    // Ankündigung vor einer AutoBIN-Kopfzeile („Starte …-Download“) gehört
    // nicht zum Text.
    while lines.last().is_some_and(|l| {
        let t = l.trim();
        t.is_empty() || (t.starts_with("Starte ") && t.ends_with("-Download"))
    }) {
        lines.pop();
    }
    if lines.is_empty() {
        String::new()
    } else {
        format!("{}\n", lines.join("\n"))
    }
}

/// Zahl in der letzten Klammer `(N)` der Zeile.
fn last_paren_number(line: &str) -> Option<i64> {
    let close = line.rfind(')')?;
    let open = line[..close].rfind('(')?;
    line[open + 1..close].trim().parse().ok()
}

fn no_password(l: &str) -> bool {
    l.starts_with("Befehl nicht verfuegbar ohne Passwort")
        || l.starts_with("Command not available without password")
}

/// Wertet die Antwort der Box nach dem Senden aus.
pub fn parse_send_result(text: &str) -> SendOutcome {
    for line in text_lines(text) {
        let l = line.trim();
        // Binärmail: „10528 Bytes, 3 Zeilen fuer … (127) gespeichert.“
        let z = l
            .split_once(" Bytes, ")
            .filter(|(b, _)| !b.is_empty() && b.bytes().all(|c| c.is_ascii_digit()))
            .map_or(l, |(_, r)| r);
        let digits = z.bytes().take_while(u8::is_ascii_digit).count();
        let after = &z[digits..];
        if digits > 0
            && (after.starts_with(" Zeilen fuer ") || after.starts_with(" lines stored for "))
        {
            if let Some(n) = last_paren_number(l) {
                return SendOutcome::Stored { number: n };
            }
        }
        if l.starts_with("REJ - ")
            || l.starts_with("LATER - ")
            || l.starts_with("No, ")
            || no_password(l)
            || l.starts_with("Keine Nachricht abgespeichert")
            || l.starts_with("No message stored")
            || (l.starts_with("Zielrubrik ") && l.contains("nicht moeglich"))
            || (l.starts_with("Board ") && l.contains("is not possible"))
        {
            return SendOutcome::Rejected(l.to_string());
        }
    }
    SendOutcome::Unclear
}

/// Wertet die Antwort der Box auf `E` aus. Unklares gilt nie als gelöscht.
pub fn parse_erase(text: &str) -> EraseOutcome {
    let mut first_other = String::new();
    for line in text_lines(text) {
        let l = line.trim();
        if l.is_empty() || prompt_dir(l).is_some() {
            continue;
        }
        let many_de = l.ends_with(" Nachrichten werden geloescht.");
        let many_en = l.ends_with(" messages will be erased.");
        if l == "Nachricht wird geloescht." || l == "Message will be erased." || many_de || many_en
        {
            return EraseOutcome::Erased;
        }
        if l.starts_with("Keine Nachricht gefunden")
            || l.starts_with("No such message found")
            || l.starts_with("Nachricht ist geloescht")
            || l.starts_with("Message is erased")
        {
            return EraseOutcome::NotFound;
        }
        if l.starts_with("Zugriff verweigert")
            || l.starts_with("Permission denied")
            || no_password(l)
        {
            return EraseOutcome::Denied(l.to_string());
        }
        if first_other.is_empty() {
            first_other = l.to_string();
        }
    }
    EraseOutcome::Denied(first_other)
}

fn range_text(r: Range) -> String {
    match r {
        Range::Last(k) => format!("-{k}"),
        Range::From(n) => format!("{n}-"),
        Range::Span(a, b) => format!("{a}-{b}"),
        Range::One(n) => n.to_string(),
    }
}

pub fn cmd_dir(dir: &str, range: Range) -> String {
    format!("D {dir} {}", range_text(range))
}

pub fn cmd_read(dir: &str, range: Range) -> String {
    format!("R {dir} {}", range_text(range))
}

pub fn cmd_erase(dir: &str, n: i64) -> String {
    format!("E {dir} {n}")
}

/// `S <call>` bzw. `S <call> @ <bbs>` aus `call@bbs`.
pub fn cmd_send(to: &str) -> String {
    match to.split_once('@') {
        Some((call, bbs)) if !bbs.trim().is_empty() => {
            format!("S {} @ {}", call.trim(), bbs.trim())
        }
        Some((call, _)) => format!("S {}", call.trim()),
        None => format!("S {}", to.trim()),
    }
}

pub fn cmd_quit() -> &'static str {
    "Q"
}

const GROUP_PREFIX: &str = "ampr.bbs.";

/// `ampr.bbs.vereine.oevsv` -> `VEREINE/OEVSV`.
pub fn box_dir_of_group(group: &str) -> String {
    let g = group.strip_prefix(GROUP_PREFIX).unwrap_or(group);
    g.replace('.', "/").to_uppercase()
}

/// `VEREINE/OEVSV` -> `ampr.bbs.vereine.oevsv`.
pub fn group_of_box_dir(dir: &str) -> String {
    format!("{GROUP_PREFIX}{}", dir.replace('/', ".").to_lowercase())
}

/// Entschärft Zeilen, die für die Box Befehle oder Endmarken wären. Es wird
/// `.` angehängt statt eines Leerzeichens, weil die Box Leerzeichen am Ende
/// abschneiden könnte.
pub fn defuse_text(body: &str) -> Vec<String> {
    // Auch ein einzelnes CR beginnt für die Box eine neue Zeile.
    let norm = body.replace("\r\n", "\n").replace('\r', "\n");
    norm.lines()
        .map(|l| {
            let clean: String = l
                .chars()
                .filter(|c| *c == '\t' || !c.is_ascii_control())
                .collect();
            let mut line = clean.trim_end().to_string();
            let up = line.to_ascii_uppercase();
            let lead = up == "/EX"
                || up == "/AB"
                || up.starts_with("//E")
                || up.starts_with("#BIN#")
                || up.starts_with("#DIDADIT#");
            if up.ends_with("NNNN") || up.ends_with("***END") {
                line.push('.');
            }
            if lead {
                line.insert(0, ' ');
            }
            line
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fixture laden; wie auf AX.25 über CR gewandelt und zurück (LF im Repo,
    /// unabhängig von Git-Zeilenenden).
    fn fx(s: &str) -> String {
        // Erst Git-Zeilenenden (CRLF unter Windows) vereinheitlichen, dann das
        // letzte Zeilenende weg: der Prompt hat keines.
        let s = s.replace("\r\n", "\n");
        let s = s.strip_suffix('\n').unwrap_or(&s);
        s.replace('\n', "\r").replace('\r', "\n")
    }
    fn fx_login() -> String {
        fx(include_str!("fixtures/openbcm/login.txt"))
    }
    fn fx_dir_personal() -> String {
        fx(include_str!("fixtures/openbcm/dir_personal.txt"))
    }
    fn fx_dir_board() -> String {
        fx(include_str!("fixtures/openbcm/dir_board.txt"))
    }
    fn fx_read_personal() -> String {
        fx(include_str!("fixtures/openbcm/read_personal.txt"))
    }
    fn fx_read_board() -> String {
        fx(include_str!("fixtures/openbcm/read_board.txt"))
    }
    fn fx_read_range() -> String {
        fx(include_str!("fixtures/openbcm/read_range.txt"))
    }
    fn fx_case(src: &str, label: &str) -> String {
        let src = fx(src);
        src.lines()
            .find_map(|l| l.strip_prefix(&format!("{label}|")))
            .unwrap_or_else(|| panic!("Fall {label} fehlt"))
            .to_string()
    }
    fn err_case(label: &str) -> String {
        fx_case(include_str!("fixtures/openbcm/errors.txt"), label)
    }
    fn erase_case(label: &str) -> String {
        fx_case(include_str!("fixtures/openbcm/erase.txt"), label)
    }

    #[test]
    fn binary_mail_text_ends_before_didadit() {
        // Mitschnitt 05.12.2026: Text, dann Ankündigung, Übertragung, Erfolgsmeldung.
        let body = "Hallo das ist ein Text mit Anhang.\n\n73 de Mike\nStarte DIDADIT-Download\n\n\
                    #DIDADIT#\n\nDIDADIT-TX OK (1272 bit/s)\n\n";
        assert_eq!(
            binary_mail_text(body),
            "Hallo das ist ein Text mit Anhang.\n\n73 de Mike\n"
        );
        assert_eq!(
            binary_mail_text("\nStarte DIDADIT-Download\n#DIDADIT#\n"),
            ""
        );
    }

    #[test]
    fn binary_mail_text_ends_before_autobin_header() {
        let body = "Text vor dem Anhang.\n73\n\n#BIN#1234#|5678#$5A3B1C2D#bild.png\n";
        assert_eq!(binary_mail_text(body), "Text vor dem Anhang.\n73\n");
        assert_eq!(
            binary_mail_text("Text\nStarte AutoBIN-Download\n#BIN#10#|1#x.zip\n"),
            "Text\n"
        );
        // Ohne gültige Kopfzeile bleibt `#BIN#` Text.
        assert_eq!(binary_mail_text("a\n#BIN#\nb\n"), "a\n#BIN#\nb\n");
    }

    #[test]
    fn prompts() {
        assert_eq!(prompt_dir("foo\n1(OE2WAO)-->"), Some("OE2WAO".into()));
        assert_eq!(
            prompt_dir("2(VEREINE/OEVSV)-->"),
            Some("VEREINE/OEVSV".into())
        );
        assert_eq!(prompt_dir("x\n(OE2WAO)-->\n"), None);
        assert_eq!(prompt_dir("x\n(OE2WAO)--"), None);
        assert_eq!(prompt_dir("x\n()-->"), None);
        assert_eq!(prompt_dir(&fx_login()), Some("OE2WAO".into()));
        assert!(title_prompt("\nTitel >"));
        assert!(title_prompt("x\nSubject >"));
        assert!(!title_prompt("Titel >\nx"));
        let dlg = "\nNachricht fuer OE2WAO @ OE2XZR.#OE2.AUT.EU (Mike) senden,\nBeenden mit NNNN oder /EX oder CTRL-Z, Abbruch mit /AB oder CTRL-X:\n";
        assert!(text_prompt(dlg));
        assert!(text_prompt(
            "Enter text for X \nEnding with NNNN or /EX or CTRL-Z, abort with /AB or CTRL-X:\n"
        ));
        assert!(!text_prompt("Nachricht fuer OE2WAO senden,\n"));
    }

    #[test]
    fn dir_personal() {
        let DirResult::Entries { dir, entries } = parse_dir(&fx_dir_personal()) else {
            panic!("Einträge erwartet");
        };
        assert_eq!(dir, "OE2WAO");
        assert_eq!(entries.len(), 3);
        let e = &entries[2];
        assert_eq!(e.number, 125);
        assert_eq!(e.mark, ')');
        assert_eq!(e.from, "OE2WAO");
        assert_eq!(e.to, None);
        assert_eq!(e.date, (5, 12, 2026));
        assert_eq!(e.time, Some((0, 17)));
        assert_eq!(e.lines, 3);
        assert_eq!(e.at, "OE2XZR");
        assert_eq!(e.subject, "Test 4");
        assert_eq!(entries[1].number, 118);
        assert_eq!(entries[1].mark, 'r');
        assert_eq!(entries[1].subject, "Re: Urlaub für alle");
        assert_eq!(entries[0].mark, ')');
    }

    #[test]
    fn dir_in_login_block() {
        let DirResult::Entries { dir, entries } = parse_dir(&fx_login()) else {
            panic!("Einträge erwartet");
        };
        assert_eq!(dir, "OE2WAO");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].mark, 'r');
    }

    #[test]
    fn dir_board() {
        let DirResult::Entries { dir, entries } = parse_dir(&fx_dir_board()) else {
            panic!("Einträge erwartet");
        };
        assert_eq!(dir, "VEREINE/OEVSV");
        assert_eq!(entries.len(), 2);
        let e = &entries[0];
        assert_eq!(e.number, 74);
        assert_eq!(e.mark, ' ');
        assert_eq!(e.from, "OE5ZYW");
        assert_eq!(e.to, Some("OEVSV".into()));
        assert_eq!(e.date, (10, 9, 2024));
        assert_eq!(e.time, None);
        assert_eq!(e.lines, 5);
        assert_eq!(e.at, "OE");
        assert_eq!(e.subject, "OE5ZYV ausser Betrieb");
        assert_eq!(entries[1].lines, 61);
    }

    #[test]
    fn dir_errors() {
        assert_eq!(parse_dir(&err_case("unknown_de")), DirResult::Unknown);
        assert_eq!(parse_dir(&err_case("unknown_en")), DirResult::Unknown);
        assert_eq!(parse_dir(&err_case("empty_de")), DirResult::Empty);
        assert_eq!(parse_dir(&err_case("empty_en")), DirResult::Empty);
        assert_eq!(parse_dir(&err_case("unread_de")), DirResult::Empty);
        assert_eq!(parse_dir(&err_case("none_de")), DirResult::Empty);
        assert_eq!(parse_dir("irgendwas\n1(X)-->"), DirResult::Unknown);
    }

    #[test]
    fn personal_dir_empty_in_any_language() {
        // Hinweis in anderer Sprache (Wortlaut beliebig): leer, kein Fehler.
        for t in [
            "Nessun messaggio per OE2WAO @ OE2XZR.#OE2.AUT.EU.\n1(OE2WAO)-->",
            "Aucun message pour OE2WAO.\n1(OE2WAO)-->",
            "\n1(OE2WAO)-->",
            &err_case("empty_de"),
        ] {
            assert_eq!(parse_dir_personal(t), DirResult::Empty, "{t}");
        }
        // Listenzeilen werden weiter gelesen …
        assert!(matches!(
            parse_dir_personal(&fx_dir_personal()),
            DirResult::Entries { .. }
        ));
        // … und eine unbekannte Listenform bleibt ein Fehler, statt still
        // als leer zu gelten.
        assert_eq!(
            parse_dir_personal("  12 seltsames Format\n1(OE2WAO)-->"),
            DirResult::Unknown
        );
    }

    #[test]
    fn read_personal() {
        let v = parse_read(&fx_read_personal());
        assert_eq!(v.len(), 1);
        let m = &v[0];
        assert_eq!(m.from, "OE5ZYX");
        assert_eq!(m.to, "OE2WAO");
        assert_eq!(m.at, "OE2XZR.#OE2.AUT.E");
        assert_eq!(m.lines, 2);
        assert_eq!(m.bytes, 44);
        assert_eq!(m.bid, "TB[OE2XZR01Z");
        assert!(!m.bulletin);
        assert_eq!(m.subject, "Testnachricht");
        assert_eq!(m.body, "Dies ist ein Test.\nZweite Zeile.");
        assert_eq!(m.body.lines().count(), 2);
        assert!(m.header_lines.iter().any(|l| l.starts_with("From: OE5ZYX")));
        assert!(m.header_lines.iter().any(|l| l.starts_with("Sent: 261129")));
        assert!(!m.header_lines.iter().any(|l| l.is_empty()));
    }

    #[test]
    fn date_ms_is_utc() {
        let v = parse_read(&fx_read_personal());
        // 2026-11-29 16:38:00 UTC
        assert_eq!(v[0].date_ms, Some(1_795_970_280_000));
        let epoch = parse_read("A > B 01.01.26 00:00z 1 Lines 1 Bytes\nSubj: x\n\nt\n");
        assert_eq!(epoch[0].date_ms, Some(1_767_225_600_000));
    }

    #[test]
    fn read_board() {
        let v = parse_read(&fx_read_board());
        assert_eq!(v.len(), 1);
        let m = &v[0];
        assert!(m.bulletin);
        assert_eq!(m.bid, "A9YOE2XZR00W");
        assert_eq!(m.to, "OEVSV");
        assert_eq!(m.at, "OE");
        assert_eq!(m.subject, "Treffen am Samstag");
        assert_eq!(
            m.body,
            "Wir treffen uns am Samstag.\nBitte anmelden.\nDanke!"
        );
    }

    #[test]
    fn read_range_splits_only_before_header() {
        let all = fx_read_range();
        let v = parse_read(&all);
        assert_eq!(v.len(), 3);
        assert_eq!(v[0].subject, "Eins");
        assert_eq!(v[0].body, "Text eins.\nNoch mehr.");
        assert_eq!(v[1].subject, "Zwei");
        let dash = "-".repeat(79);
        assert_eq!(v[1].body, format!("Oben\n{dash}\nUnten"));
        assert_eq!(v[2].subject, "Drei");
        assert_eq!(v[2].body, "Nur eine Zeile");
        assert_eq!(v[2].bid, "TB[OE2XZR03Z");
        // nur die ersten beiden Mails (Text bis vor die dritte Trennzeile)
        let cut = all.rfind(&format!("{dash}\nOE2WAO")).unwrap();
        assert_eq!(parse_read(&all[..cut]).len(), 2);
    }

    #[test]
    fn read_nothing() {
        assert!(parse_read("\nKeine Nachricht gefunden.\n1(OE2WAO)-->").is_empty());
    }

    #[test]
    fn send_results() {
        assert_eq!(
            parse_send_result("3 Zeilen fuer OE2WAO @ OE2XZR (125) gespeichert."),
            SendOutcome::Stored { number: 125 }
        );
        assert_eq!(
            parse_send_result(&fx(include_str!("fixtures/openbcm/send_ok.txt"))),
            SendOutcome::Stored { number: 125 }
        );
        assert_eq!(
            parse_send_result("\n12 lines stored for OE7ZYU @ OE7XLR8 (4711) \n1(X)-->"),
            SendOutcome::Stored { number: 4711 }
        );
        // Binärmail (Mitschnitt 05.12.2026, Hochladen per DIDADIT im S-Dialog)
        assert_eq!(
            parse_send_result(
                "\nDIDADIT-RX OK (4208 bit/s)\n\nDIDADIT-RX OK 48628/BDF4h, 4208 bit/s\n\
                 10528 Bytes, 3 Zeilen fuer OE2WAO @ OE2XZR (127) gespeichert.\n"
            ),
            SendOutcome::Stored { number: 127 }
        );
        assert_eq!(
            parse_send_result(&fx(include_str!("fixtures/openbcm/send_rej.txt"))),
            SendOutcome::Rejected("REJ - USER UNKNOWN".into())
        );
        assert!(matches!(
            parse_send_result("LATER - DISK IS FULL\n"),
            SendOutcome::Rejected(_)
        ));
        assert!(matches!(
            parse_send_result("No, BID already received\n"),
            SendOutcome::Rejected(_)
        ));
        assert!(matches!(
            parse_send_result("Befehl nicht verfuegbar ohne Passwort.\n"),
            SendOutcome::Rejected(_)
        ));
        assert!(matches!(
            parse_send_result("Command not available without password.\n"),
            SendOutcome::Rejected(_)
        ));
        assert!(matches!(
            parse_send_result("Keine Nachricht abgespeichert.\n"),
            SendOutcome::Rejected(_)
        ));
        assert!(matches!(
            parse_send_result("No message stored.\n"),
            SendOutcome::Rejected(_)
        ));
        assert_eq!(parse_send_result("1(OE2WAO)-->"), SendOutcome::Unclear);
    }

    #[test]
    fn erase_results() {
        assert_eq!(parse_erase(&erase_case("de")), EraseOutcome::Erased);
        assert_eq!(parse_erase(&erase_case("en")), EraseOutcome::Erased);
        assert_eq!(parse_erase(&erase_case("many_de")), EraseOutcome::Erased);
        assert_eq!(parse_erase(&erase_case("none_de")), EraseOutcome::NotFound);
        assert_eq!(parse_erase(&erase_case("none_en")), EraseOutcome::NotFound);
        assert_eq!(
            parse_erase(&erase_case("denied_de")),
            EraseOutcome::Denied("Zugriff verweigert.".into())
        );
        assert!(matches!(
            parse_erase(&erase_case("denied_en")),
            EraseOutcome::Denied(_)
        ));
        assert!(matches!(
            parse_erase(&erase_case("nopw_de")),
            EraseOutcome::Denied(_)
        ));
        assert_eq!(
            parse_erase("\nNachricht wird geloescht.\n1(OE2WAO)-->"),
            EraseOutcome::Erased
        );
        // Unklares gilt nie als gelöscht
        assert!(matches!(
            parse_erase("1(OE2WAO)-->"),
            EraseOutcome::Denied(_)
        ));
    }

    #[test]
    fn commands() {
        assert_eq!(cmd_dir("OE2WAO", Range::Last(10)), "D OE2WAO -10");
        assert_eq!(
            cmd_dir("VEREINE/OEVSV", Range::From(74)),
            "D VEREINE/OEVSV 74-"
        );
        assert_eq!(cmd_read("OE2WAO", Range::One(117)), "R OE2WAO 117");
        assert_eq!(cmd_read("OE2WAO", Range::Span(3, 5)), "R OE2WAO 3-5");
        assert_eq!(cmd_erase("OE2WAO", 117), "E OE2WAO 117");
        assert_eq!(cmd_send("OE7ZYU"), "S OE7ZYU");
        assert_eq!(cmd_send("OE7ZYU@OE7XLR8"), "S OE7ZYU @ OE7XLR8");
        assert_eq!(cmd_quit(), "Q");
    }

    #[test]
    fn group_mapping() {
        assert_eq!(box_dir_of_group("ampr.bbs.vereine.oevsv"), "VEREINE/OEVSV");
        assert_eq!(group_of_box_dir("ALLE/TEST"), "ampr.bbs.alle.test");
        assert_eq!(group_of_box_dir("VEREINE/OEVSV"), "ampr.bbs.vereine.oevsv");
    }

    #[test]
    fn defuses_end_markers() {
        let body =
            "/ex\n/AB\nEnde NNNN\nxx***end\n//e test\n#BIN#123\na\u{1A}b\nnormal\n  /EX mitten";
        let out = defuse_text(body);
        assert_eq!(
            out,
            vec![
                " /ex",
                " /AB",
                "Ende NNNN.",
                "xx***end.",
                " //e test",
                " #BIN#123",
                "ab",
                "normal",
                "  /EX mitten"
            ]
        );
        assert_eq!(defuse_text("x\u{18}y\nnnnn\n"), vec!["xy", "nnnn."]);
    }

    #[test]
    fn defuses_markers_with_trailing_space() {
        assert_eq!(
            defuse_text("Ende NNNN  \n/EX \nxx***END \n/ab\t"),
            vec!["Ende NNNN.", " /EX", "xx***END.", " /ab"]
        );
    }

    #[test]
    fn splits_on_lone_cr() {
        assert_eq!(defuse_text("a\rNNNN"), vec!["a", "NNNN."]);
        assert_eq!(defuse_text("a\r\nb\nc"), vec!["a", "b", "c"]);
    }

    #[test]
    fn strips_control_chars() {
        assert_eq!(defuse_text("\u{7}x\u{1B}y"), vec!["xy"]);
        assert_eq!(defuse_text("a\tb\u{7F}"), vec!["a\tb"]);
    }
}
