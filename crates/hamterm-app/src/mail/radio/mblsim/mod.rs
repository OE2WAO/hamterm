//! Simulierte MBL-Box (BPQMail, FBB englisch/deutsch) für Tests: antwortet
//! synchron mit den Texten aus den Recherche-Dokumenten
//! (`docs/protokolle/bpqmail-benutzerdialog.md`,
//! `docs/protokolle/fbb-benutzerdialog.md`), so wie die
//! Fixtures der Profile sie zeigen. Muster: `bcmsim.rs`.
//!
//! Nummern gelten boxweit. Sichtbar sind eigene persönliche Mails (an oder
//! von mir) und alle Bulletins; fremde persönliche Mails (`other`) und
//! zurückgehaltene (Status `H`) sieht der Benutzer nicht.

mod bpq;
mod fbb;
#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::link::{BoxLink, LineNormalizer, RadioError};
use super::mbl::{FbbLang, MblKind};
use crate::settings::MailCharset;

/// Größte Länge eines gelieferten Stücks (wie ein Paket): Zeilen, SID und
/// Prompt kommen so auch über Stückgrenzen.
const CHUNK: usize = 128;

/// Eine Nachricht der Box.
#[derive(Clone, Debug)]
struct Msg {
    number: i64,
    /// `P` oder `B`.
    kind: char,
    /// `N`, `Y`, `K` (gelöscht), `H` (zurückgehalten).
    status: char,
    to: String,
    /// Route bzw. @BBS (leer = keine).
    at: String,
    from: String,
    subject: String,
    /// Text mit `\n` als Zeilenende.
    body: String,
    bid: String,
    /// Hier eingegeben (FBB-Spalte `L`).
    local: bool,
}

impl Msg {
    fn body_lines(&self) -> impl Iterator<Item = &str> {
        self.body.split('\n')
    }

    /// Größe in Bytes wie gespeichert (Zeilen mit CRLF).
    fn size(&self) -> usize {
        self.body_lines().map(|l| l.len() + 2).sum()
    }

    /// Erster Teil der Route (bis zum Punkt), wie in Listen und Bestätigung.
    fn via(&self) -> &str {
        self.at.split('.').next().unwrap_or("")
    }
}

/// Eine über `SP`/`SB` abgelegte Nachricht.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MblSent {
    pub number: i64,
    /// `P` oder `B`.
    pub kind: char,
    pub to: String,
    pub at: Option<String>,
    pub subject: String,
    /// Textzeilen mit `\n` verbunden, ohne Endmarke (wie empfangen, also
    /// mit führenden Leerzeichen entschärfter Zeilen).
    pub body: String,
    /// BPQ hält die Mail zurück (`hold_new`).
    pub held: bool,
}

/// Zum Prüfen in Tests: was die Box erhalten hat.
#[derive(Debug, Default)]
pub struct MblState {
    pub sent: Vec<MblSent>,
    /// Gelöschte Nummern.
    pub killed: Vec<i64>,
    /// Eingabezeilen am Knoten, in der Befehlsphase und an
    /// Umbruch-Aufforderungen (nicht Titel/Text des Sendedialogs).
    pub commands: Vec<String>,
    /// Unbekannte bzw. ungültige Befehle.
    pub errors: usize,
    /// Antworten auf die Fragen beim ersten Besuch.
    pub answers: Vec<String>,
    pub closed: bool,
}

/// Werte für Begrüßung und Prompt.
struct Greeting<'a> {
    own: &'a str,
    name: &'a str,
    box_call: &'a str,
    active: usize,
    latest: i64,
    listed: i64,
}

/// Bedeutung einer Zeile im Texteingabe-Modus.
enum TextLine {
    Text,
    /// Ende; der Text vor Strg-Z gehört noch dazu.
    End(Option<String>),
    /// Abbruch (FBB `/AB`).
    Abort,
}

/// Texte und Formate einer Box (je Boxtyp und Sprache).
trait Texts: Sync {
    fn sid(&self, new_user: bool) -> &'static str;
    fn greeting(&self, g: &Greeting) -> String;
    /// Text vor der ersten Frage beim ersten Besuch.
    fn first_contact(&self, g: &Greeting) -> String;
    fn questions(&self) -> &'static [&'static str];
    /// Text nach der letzten Antwort (vor dem Prompt).
    fn after_questions(&self, g: &Greeting) -> String;
    fn prompt(&self, channel: usize, g: &Greeting) -> String;
    /// Hinweis vor jedem Prompt bei ungelesenen persönlichen Mails.
    fn notice(&self, unread: usize, name: &str) -> String;
    /// Liste samt Kopf; `plain` = `L` ohne Argument.
    fn list(&self, msgs: &[&Msg], lc: &str, plain: bool) -> String;
    fn read(&self, m: &Msg) -> String;
    fn read_denied(&self, n: i64) -> String;
    fn read_missing(&self, n: i64) -> String;
    fn killed(&self, n: i64) -> String;
    fn kill_denied(&self, n: i64) -> String;
    fn kill_missing(&self, n: i64) -> String;
    fn to_missing(&self) -> String;
    fn title_prompt(&self, to: &str) -> String;
    fn text_prompt(&self) -> String;
    fn cancelled(&self, to: &str) -> String;
    fn text_line(&self, line: &str) -> TextLine;
    fn confirm(&self, m: &Msg) -> String;
    /// Unbekannter Befehl (`word` wie eingegeben).
    fn invalid(&self, word: &str) -> String;
    /// Unbekannte Listen-Option (`L…`).
    fn list_option(&self, word: &str) -> String;
    /// Beim so vielten Fehler trennt die Box.
    fn max_errors(&self) -> usize;
    /// Text vor dem Trennen wegen zu vieler Fehler.
    fn too_many(&self) -> &'static str;
    fn bye(&self, box_call: &str) -> String;
    /// Umbruch-Aufforderung (ohne Zeilenende).
    fn pause(&self, list: bool) -> &'static str;
    fn aborted(&self) -> &'static str;
    /// Pause auch, wenn die Seite genau am Ende voll ist (FBB).
    fn pause_when_full(&self) -> bool;
    /// Zeile trennt die Verbindung (BPQ, auch im Mailtext).
    fn drops_link(&self, _line: &str) -> bool {
        false
    }
    fn bid(&self, n: i64, box_call: &str) -> String;
}

static BPQ: bpq::BpqTexts = bpq::BpqTexts;
static FBB_EN: fbb::FbbTexts = fbb::FbbTexts { lang: FbbLang::En };
static FBB_DE: fbb::FbbTexts = fbb::FbbTexts { lang: FbbLang::De };

/// Builder der simulierten Box.
pub struct MblSim {
    kind: MblKind,
    lang: FbbLang,
    own: String,
    box_call: String,
    mails: Vec<Msg>,
    new_user: bool,
    /// Antwort auf Frage Nr. i nicht annehmen (Frage erneut stellen).
    reject_answer: Option<usize>,
    /// Umbruch-Aufforderung schon in der Begrüßung (vor dem Prompt).
    login_paging: bool,
    hold_new: bool,
    paging: usize,
    lc: Option<String>,
    prompt: Option<String>,
    silent_after: Option<String>,
    drop_after: Option<usize>,
    node: Option<(String, String)>,
    invalid_on: Option<String>,
    unknown_confirm: bool,
    abort_on: Option<(String, Arc<AtomicBool>)>,
    state: Arc<Mutex<MblState>>,
}

impl MblSim {
    /// Box vom Typ `kind` mit Rufzeichen `box_call`; `own` ist der Benutzer.
    pub fn new(kind: MblKind, own: &str, box_call: &str) -> Self {
        MblSim {
            kind,
            lang: FbbLang::En,
            own: own.to_ascii_uppercase(),
            box_call: box_call.to_ascii_uppercase(),
            mails: vec![],
            new_user: false,
            reject_answer: None,
            login_paging: false,
            hold_new: false,
            paging: 0,
            lc: None,
            prompt: None,
            silent_after: None,
            drop_after: None,
            node: None,
            invalid_on: None,
            unknown_confirm: false,
            abort_on: None,
            state: Arc::new(Mutex::new(MblState::default())),
        }
    }

    /// Sprache der FBB-Box (BPQ: ohne Wirkung).
    pub fn lang(mut self, lang: FbbLang) -> Self {
        self.lang = lang;
        self
    }

    fn texts(&self) -> &'static dyn Texts {
        match (self.kind, self.lang) {
            (MblKind::Bpq, _) => &BPQ,
            (MblKind::Fbb, FbbLang::En) => &FBB_EN,
            (MblKind::Fbb, FbbLang::De) => &FBB_DE,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn add(
        mut self,
        n: i64,
        kind: char,
        to: &str,
        at: &str,
        from: &str,
        subject: &str,
        body: &str,
    ) -> Self {
        let bid = self.texts().bid(n, &self.box_call);
        self.mails.push(Msg {
            number: n,
            kind,
            status: 'N',
            to: to.to_ascii_uppercase(),
            at: at.to_ascii_uppercase(),
            from: from.to_ascii_uppercase(),
            subject: subject.into(),
            body: body.into(),
            bid,
            local: false,
        });
        self
    }

    /// Persönliche Mail an den Benutzer (ungelesen, Route = Box).
    pub fn personal(self, n: i64, from: &str, subject: &str, body: &str) -> Self {
        let (own, at) = (self.own.clone(), self.box_call.clone());
        self.add(n, 'P', &own, &at, from, subject, body)
    }

    /// Bulletin an die Rubrik `to_cat` (ohne Route).
    pub fn bulletin(self, n: i64, to_cat: &str, from: &str, subject: &str, body: &str) -> Self {
        self.add(n, 'B', to_cat, "", from, subject, body)
    }

    /// Fremde persönliche Mail (an `to`): für den Benutzer unsichtbar.
    pub fn other(self, n: i64, to: &str, from: &str, subject: &str, body: &str) -> Self {
        let at = self.box_call.clone();
        self.add(n, 'P', to, &at, from, subject, body)
    }

    /// Eigene BID für Nachricht `n` (Vorgabe `<n>_<Box>`).
    pub fn bid(mut self, n: i64, bid: &str) -> Self {
        for m in self.mails.iter_mut().filter(|m| m.number == n) {
            m.bid = bid.into();
        }
        self
    }

    /// Erster Besuch: BPQ fragt den Namen, FBB (askinfo) vier Angaben.
    pub fn new_user(mut self) -> Self {
        self.new_user = true;
        self
    }

    /// Erster Besuch: die Antwort auf Frage Nr. `i` (ab 0) nimmt die Box nie
    /// an, sie stellt die Frage erneut.
    pub fn reject_answer(mut self, i: usize) -> Self {
        self.reject_answer = Some(i);
        self
    }

    /// Umbruch-Aufforderung gleich nach der Begrüßung (z. B. lange Liste
    /// neuer Mails bei der Anmeldung); Hinweis und Prompt erst danach.
    pub fn paging_at_login(mut self) -> Self {
        self.login_paging = true;
        self
    }

    /// BPQ: gesendete Mails bekommen Status `H` und sind unsichtbar.
    pub fn hold_new(mut self) -> Self {
        self.hold_new = true;
        self
    }

    /// Umbruch-Aufforderung nach so vielen Ausgabezeilen (0 = aus).
    pub fn paging(mut self, lines: usize) -> Self {
        self.paging = lines;
        self
    }

    /// FBB: Rubrikenfilter `LC` des Kontos (nur diese Bulletins).
    pub fn lc_filter(mut self, lc: &str) -> Self {
        self.lc = Some(lc.to_ascii_uppercase());
        self
    }

    /// Eigener Prompt-Text statt der Vorgabe der Box.
    pub fn custom_prompt(mut self, prompt: &str) -> Self {
        self.prompt = Some(prompt.into());
        self
    }

    /// Nach einer Eingabezeile mit diesem Anfang antwortet die Box nie mehr.
    pub fn silent_after(mut self, prefix: &str) -> Self {
        self.silent_after = Some(prefix.to_ascii_uppercase());
        self
    }

    /// Nach so vielen gelieferten Bytes bricht die Leitung ab.
    pub fn drop_after_bytes(mut self, n: usize) -> Self {
        self.drop_after = Some(n);
        self
    }

    /// Die Box liegt hinter dem Knoten `node`: erst der Befehl `app_cmd`
    /// (Groß/Klein egal) führt mit `Connected to <APP>` zur Box.
    pub fn behind_node(mut self, node: &str, app_cmd: &str) -> Self {
        self.node = Some((node.to_ascii_uppercase(), app_cmd.to_ascii_uppercase()));
        self
    }

    /// Befehle mit diesem Anfang (Groß/Klein egal) beantwortet die Box mit
    /// ihrem Fehlertext (zählt als Fehler).
    pub fn invalid_on(mut self, prefix: &str) -> Self {
        self.invalid_on = Some(prefix.to_ascii_uppercase());
        self
    }

    /// Die Box legt gesendete Mails ab, bestätigt sie aber mit einem Text,
    /// den kein Profil kennt.
    pub fn unknown_confirmation(mut self) -> Self {
        self.unknown_confirm = true;
        self
    }

    /// Empfängt die Box eine Zeile mit diesem Anfang (in jedem Modus, auch
    /// Titel/Text), setzt sie `flag` (Abbruch durch den Nutzer nachstellen).
    pub fn abort_on(mut self, prefix: &str, flag: Arc<AtomicBool>) -> Self {
        self.abort_on = Some((prefix.to_string(), flag));
        self
    }

    pub fn state(&self) -> Arc<Mutex<MblState>> {
        self.state.clone()
    }

    pub fn link(self) -> MblSimLink {
        let tx = self.texts();
        let mut l = MblSimLink {
            tx,
            queue: VecDeque::new(),
            mode: Mode::Command,
            inbuf: String::new(),
            norm: LineNormalizer::default(),
            delivered: 0,
            dropped: false,
            silent: false,
            sent_bytes: 0,
            recv_bytes: 0,
            prompts: 0,
            name: String::from("Mike"),
            cfg: self,
        };
        if l.cfg.node.is_some() {
            l.mode = Mode::Node;
        } else {
            l.login();
        }
        l
    }
}

enum Mode {
    Node,
    /// Frage `n` beim ersten Besuch steht aus.
    Question(usize),
    Command,
    Paging {
        rest: VecDeque<String>,
        list: bool,
    },
    Title {
        kind: char,
        to: String,
        at: Option<String>,
    },
    Text {
        kind: char,
        to: String,
        at: Option<String>,
        subject: String,
        lines: Vec<String>,
    },
}

/// Erkannter Befehl.
enum Cmd {
    Empty,
    Bye,
    List(Option<String>),
    Last(usize),
    BadList(String),
    Read(Vec<i64>),
    Kill(Vec<i64>),
    Send(char, Vec<String>),
    Invalid(String),
}

/// Nummern-Argumente (`R 1 2`); `None`, wenn eins keine Zahl ist.
fn numbers(words: &[&str]) -> Option<Vec<i64>> {
    words.iter().map(|w| w.parse().ok()).collect()
}

/// Leitung zur simulierten Box.
pub struct MblSimLink {
    cfg: MblSim,
    tx: &'static dyn Texts,
    queue: VecDeque<String>,
    mode: Mode,
    inbuf: String,
    norm: LineNormalizer,
    delivered: usize,
    dropped: bool,
    silent: bool,
    sent_bytes: u64,
    recv_bytes: u64,
    /// Bisher gesendete Prompts (FBB-Kanalzahl).
    prompts: usize,
    name: String,
}

impl MblSimLink {
    fn greeting_values(&self) -> (usize, i64) {
        let active = self.cfg.mails.iter().filter(|m| self.visible(m)).count();
        let latest = self.cfg.mails.iter().map(|m| m.number).max().unwrap_or(0);
        (active, latest)
    }

    /// Text mit den Werten der Begrüßung bilden.
    fn with_greeting(&self, f: impl Fn(&Greeting) -> String) -> String {
        let (active, latest) = self.greeting_values();
        f(&Greeting {
            own: &self.cfg.own,
            name: &self.name,
            box_call: &self.cfg.box_call,
            active,
            latest,
            listed: (latest - 20).max(0),
        })
    }

    fn login(&mut self) {
        let tx = self.tx;
        let sid = tx.sid(self.cfg.new_user);
        if self.cfg.new_user {
            let first = self.with_greeting(|g| tx.first_contact(g));
            self.push(format!("{sid}{first}{}", tx.questions()[0]));
            self.mode = Mode::Question(0);
        } else {
            let g = self.with_greeting(|g| tx.greeting(g));
            if self.cfg.login_paging {
                self.push(format!("{sid}{g}{}", tx.pause(false)));
                self.mode = Mode::Paging {
                    rest: VecDeque::new(),
                    list: false,
                };
                return;
            }
            let p = self.prompt_text();
            self.push(format!("{sid}{g}{p}"));
            self.mode = Mode::Command;
        }
    }

    /// Hinweis auf ungelesene Mails und Prompt; FBB zählt die Kanäle mit
    /// (ändert sich jeden dritten Prompt).
    fn prompt_text(&mut self) -> String {
        let channel = 1 + (self.prompts / 3) % 3;
        self.prompts += 1;
        let unread = self
            .cfg
            .mails
            .iter()
            .filter(|m| m.kind == 'P' && m.to == self.cfg.own && m.status == 'N')
            .count();
        let notice = self.tx.notice(unread, &self.name);
        let prompt = match &self.cfg.prompt {
            Some(p) => format!("{p}\n"),
            None => {
                let tx = self.tx;
                self.with_greeting(|g| tx.prompt(channel, g))
            }
        };
        format!("{notice}{prompt}")
    }

    /// Ausgabe in Stücke von höchstens `CHUNK` Bytes teilen.
    fn push(&mut self, text: String) {
        let mut rest = text.as_str();
        while !rest.is_empty() {
            let mut cut = rest.len().min(CHUNK);
            while !rest.is_char_boundary(cut) {
                cut -= 1;
            }
            self.queue.push_back(rest[..cut].to_string());
            rest = &rest[cut..];
        }
    }

    /// Sichtbar für den Benutzer (Liste, Lesen).
    fn visible(&self, m: &Msg) -> bool {
        if matches!(m.status, 'K' | 'H') {
            return false;
        }
        m.kind != 'P' || m.to == self.cfg.own || m.from == self.cfg.own
    }

    /// Gelistet: sichtbar und (FBB-LC) Bulletin der gewählten Rubrik.
    fn listed(&self) -> Vec<&Msg> {
        let mut v: Vec<&Msg> = self
            .cfg
            .mails
            .iter()
            .filter(|m| self.visible(m))
            .filter(|m| match &self.cfg.lc {
                Some(lc) => m.kind == 'P' || m.to == *lc,
                None => true,
            })
            .collect();
        v.sort_by_key(|m| std::cmp::Reverse(m.number));
        v
    }

    /// Ausgabe mit Prompt, bei eingeschaltetem Umbruch seitenweise.
    fn emit(&mut self, text: String, list: bool) {
        let rest: VecDeque<String> = text.split_inclusive('\n').map(str::to_string).collect();
        self.page(rest, list);
    }

    fn page(&mut self, mut rest: VecDeque<String>, list: bool) {
        let n = self.cfg.paging;
        let fits = if self.tx.pause_when_full() {
            rest.len() < n
        } else {
            rest.len() <= n
        };
        if n == 0 || fits {
            let all: String = rest.drain(..).collect();
            let p = self.prompt_text();
            self.push(format!("{all}{p}"));
            return;
        }
        let first: String = rest.drain(..n).collect();
        self.push(format!("{first}{}", self.tx.pause(list)));
        self.mode = Mode::Paging { rest, list };
    }

    fn reply(&mut self, text: String) {
        let p = self.prompt_text();
        self.push(format!("{text}{p}"));
    }

    fn record(&self, line: &str) {
        self.cfg
            .state
            .lock()
            .unwrap()
            .commands
            .push(line.to_string());
    }

    fn close_state(&mut self) {
        self.cfg.state.lock().unwrap().closed = true;
        self.dropped = true;
    }

    /// Ungültiger Befehl: Fehlerzähler; beim Höchststand trennt die Box.
    fn error(&mut self, text: String) {
        let errors = {
            let mut st = self.cfg.state.lock().unwrap();
            st.errors += 1;
            st.errors
        };
        if errors >= self.tx.max_errors() {
            self.push(format!("{text}{}", self.tx.too_many()));
            self.close_state();
        } else {
            self.reply(text);
        }
    }

    fn classify(&self, line: &str) -> Cmd {
        let words: Vec<&str> = line.split_whitespace().collect();
        let Some(first) = words.first() else {
            return Cmd::Empty;
        };
        let typed: String = first.chars().take(40).collect();
        let cmd = first.to_ascii_uppercase();
        let args = &words[1..];
        let bpq = self.cfg.kind == MblKind::Bpq;
        match cmd.as_str() {
            // BPQ: jeder Anfang von „Bye“; FBB: nur `B`/`BYE` ohne Argument.
            c if bpq && "BYE".starts_with(c) => Cmd::Bye,
            "B" | "BYE" if args.is_empty() => Cmd::Bye,
            "L" => Cmd::List(args.first().map(|a| a.to_string())),
            "LL" => match args.first() {
                None => Cmd::Last(1),
                Some(a) => match a.parse() {
                    Ok(n) => Cmd::Last(n),
                    Err(_) => Cmd::Invalid(typed),
                },
            },
            c if c.starts_with('L') => Cmd::BadList(typed),
            "R" => match numbers(args) {
                Some(v) if !v.is_empty() => Cmd::Read(v),
                Some(_) if bpq => Cmd::Read(vec![]),
                _ => Cmd::Invalid(typed),
            },
            "K" => match numbers(args) {
                Some(v) if !v.is_empty() => Cmd::Kill(v),
                _ => Cmd::Invalid(typed),
            },
            "S" | "SP" => Cmd::Send('P', args.iter().map(|a| a.to_string()).collect()),
            "SB" => Cmd::Send('B', args.iter().map(|a| a.to_string()).collect()),
            _ => Cmd::Invalid(typed),
        }
    }

    fn command(&mut self, line: &str) {
        self.record(line);
        let tx = self.tx;
        if let Some(p) = &self.cfg.invalid_on {
            if line.trim().to_ascii_uppercase().starts_with(p.as_str()) {
                let word = line.split_whitespace().next().unwrap_or("").to_string();
                self.error(tx.invalid(&word));
                return;
            }
        }
        match self.classify(line) {
            Cmd::Empty => self.reply(String::new()),
            Cmd::Bye => {
                self.push(tx.bye(&self.cfg.box_call));
                self.close_state();
            }
            Cmd::List(arg) => {
                let range = match arg.as_deref() {
                    None => Some((i64::MIN, i64::MAX)),
                    Some(a) => match a.split_once('-') {
                        Some((lo, "")) => lo.parse().ok().map(|lo| (lo, i64::MAX)),
                        Some((lo, hi)) => lo.parse().ok().zip(hi.parse().ok()),
                        None => a.parse().ok().map(|n| (n, n)),
                    },
                };
                let Some((lo, hi)) = range else {
                    let word = line.split_whitespace().next().unwrap_or("").to_string();
                    self.error(tx.invalid(&word));
                    return;
                };
                let msgs: Vec<&Msg> = self
                    .listed()
                    .into_iter()
                    .filter(|m| (lo..=hi).contains(&m.number))
                    .collect();
                let text = tx.list(&msgs, self.lc_text(), arg.is_none());
                self.emit(text, true);
            }
            Cmd::Last(n) => {
                let msgs: Vec<&Msg> = self.listed().into_iter().take(n).collect();
                let text = tx.list(&msgs, self.lc_text(), false);
                self.emit(text, true);
            }
            Cmd::BadList(word) => match self.cfg.kind {
                MblKind::Bpq => self.reply(tx.list_option(&word)),
                MblKind::Fbb => self.error(tx.invalid(&word)),
            },
            Cmd::Read(nums) => {
                let mut text = String::new();
                for n in nums {
                    text.push_str(&self.read_one(n));
                }
                self.emit(text, false);
            }
            Cmd::Kill(nums) => {
                let mut text = String::new();
                for n in nums {
                    text.push_str(&self.kill_one(n));
                }
                self.emit(text, false);
            }
            Cmd::Send(kind, args) => self.start_send(kind, &args),
            Cmd::Invalid(word) => self.error(tx.invalid(&word)),
        }
    }

    fn lc_text(&self) -> &str {
        self.cfg.lc.as_deref().unwrap_or("*")
    }

    fn read_one(&mut self, n: i64) -> String {
        let Some(i) = self
            .cfg
            .mails
            .iter()
            .position(|m| m.number == n && m.status != 'K')
        else {
            return self.tx.read_missing(n);
        };
        if !self.visible(&self.cfg.mails[i]) {
            return self.tx.read_denied(n);
        }
        let text = self.tx.read(&self.cfg.mails[i]);
        let own = self.cfg.own.clone();
        let m = &mut self.cfg.mails[i];
        if m.kind == 'P' && m.to == own && m.status == 'N' {
            m.status = 'Y';
        }
        text
    }

    fn kill_one(&mut self, n: i64) -> String {
        let own = self.cfg.own.clone();
        let Some(m) = self
            .cfg
            .mails
            .iter_mut()
            .find(|m| m.number == n && m.status != 'K')
        else {
            return self.tx.kill_missing(n);
        };
        let allowed = match m.kind {
            'P' => m.to == own || m.from == own,
            _ => m.from == own,
        };
        if !allowed {
            return self.tx.kill_denied(n);
        }
        m.status = 'K';
        self.cfg.state.lock().unwrap().killed.push(n);
        self.tx.killed(n)
    }

    /// `SP <an> [@ <route>]` bzw. `SP <an>@<route>`.
    fn start_send(&mut self, kind: char, args: &[String]) {
        let Some(first) = args.first() else {
            self.reply(self.tx.to_missing());
            return;
        };
        let (to, at) = match first.split_once('@') {
            Some((to, at)) => (to.to_string(), Some(at.to_string())),
            None => {
                let at = match args.get(1).map(String::as_str) {
                    Some("@") => args.get(2).cloned(),
                    _ => None,
                };
                (first.clone(), at)
            }
        };
        let to = to.to_ascii_uppercase();
        self.push(self.tx.title_prompt(&to));
        self.mode = Mode::Title {
            kind,
            to,
            at: at.map(|a| a.to_ascii_uppercase()),
        };
    }

    fn finish_send(
        &mut self,
        kind: char,
        to: String,
        at: Option<String>,
        subject: String,
        lines: Vec<String>,
    ) {
        let number = self.cfg.mails.iter().map(|m| m.number).max().unwrap_or(0) + 1;
        let held = self.cfg.kind == MblKind::Bpq && self.cfg.hold_new;
        let body = lines.join("\n");
        let msg = Msg {
            number,
            kind,
            status: if held { 'H' } else { 'N' },
            to: to.clone(),
            at: at.clone().unwrap_or_default(),
            from: self.cfg.own.clone(),
            subject: subject.clone(),
            body: body.clone(),
            bid: self.tx.bid(number, &self.cfg.box_call),
            local: true,
        };
        let text = if self.cfg.unknown_confirm {
            "Mail saved, thank you
"
            .to_string()
        } else {
            self.tx.confirm(&msg)
        };
        self.cfg.mails.push(msg);
        self.cfg.state.lock().unwrap().sent.push(MblSent {
            number,
            kind,
            to,
            at,
            subject,
            body,
            held,
        });
        self.reply(text);
    }

    fn feed_line(&mut self, line: &str) {
        if let Some((p, flag)) = &self.cfg.abort_on {
            if line.starts_with(p.as_str()) {
                flag.store(true, Ordering::Relaxed);
            }
        }
        if let Some(p) = &self.cfg.silent_after {
            if line.to_ascii_uppercase().starts_with(p.as_str()) {
                self.silent = true;
            }
        }
        if self.silent {
            self.record(line);
            return;
        }
        if !matches!(self.mode, Mode::Node) && self.tx.drops_link(line) {
            self.close_state();
            return;
        }
        let tx = self.tx;
        match std::mem::replace(&mut self.mode, Mode::Command) {
            Mode::Node => {
                self.record(line);
                let (node, app) = self.cfg.node.clone().unwrap_or_default();
                let cmd = line.trim().to_ascii_uppercase();
                if cmd == app {
                    self.push(format!("{node}}} Connected to {app}\n"));
                    self.login();
                } else if cmd == "B" || cmd == "BYE" {
                    self.close_state();
                } else {
                    self.push(format!("{node}}} Invalid command - Enter ?.\n"));
                    self.mode = Mode::Node;
                }
            }
            Mode::Question(i) => {
                let answer = line.trim();
                if answer.is_empty() || self.cfg.reject_answer == Some(i) {
                    if !answer.is_empty() {
                        self.cfg
                            .state
                            .lock()
                            .unwrap()
                            .answers
                            .push(answer.to_string());
                    }
                    self.push(tx.questions()[i].to_string());
                    self.mode = Mode::Question(i);
                    return;
                }
                self.cfg
                    .state
                    .lock()
                    .unwrap()
                    .answers
                    .push(answer.to_string());
                if i == 0 {
                    self.name = answer.to_string();
                }
                match tx.questions().get(i + 1) {
                    Some(q) => {
                        self.push(q.to_string());
                        self.mode = Mode::Question(i + 1);
                    }
                    None => {
                        let text = self.with_greeting(|g| tx.after_questions(g));
                        self.reply(text);
                    }
                }
            }
            Mode::Command => self.command(line),
            Mode::Paging { rest, list } => {
                self.record(line);
                if line.trim().to_ascii_uppercase().starts_with('A') {
                    self.reply(tx.aborted().to_string());
                } else {
                    self.page(rest, list);
                }
            }
            Mode::Title { kind, to, at } => {
                if line.trim().is_empty() {
                    self.reply(tx.cancelled(&to));
                } else {
                    self.push(tx.text_prompt());
                    self.mode = Mode::Text {
                        kind,
                        to,
                        at,
                        subject: line.to_string(),
                        lines: vec![],
                    };
                }
            }
            Mode::Text {
                kind,
                to,
                at,
                subject,
                mut lines,
            } => match tx.text_line(line) {
                TextLine::Text => {
                    lines.push(line.to_string());
                    self.mode = Mode::Text {
                        kind,
                        to,
                        at,
                        subject,
                        lines,
                    };
                }
                TextLine::End(keep) => {
                    lines.extend(keep.filter(|k| !k.is_empty()));
                    self.finish_send(kind, to, at, subject, lines);
                }
                TextLine::Abort => self.reply(tx.cancelled(&to)),
            },
        }
    }

    /// Nimmt Text entgegen (bereits normalisiert, `\n` als Zeilenende).
    fn feed_text(&mut self, text: &str) {
        self.inbuf.push_str(text);
        while let Some(i) = self.inbuf.find('\n') {
            let line: String = self.inbuf.drain(..=i).collect();
            self.feed_line(line.trim_end_matches('\n'));
            if self.dropped {
                self.inbuf.clear();
                return;
            }
        }
    }

    fn check_open(&self) -> Result<(), RadioError> {
        if self.cfg.state.lock().unwrap().closed {
            Err(RadioError::Disconnected("Box hat getrennt".into()))
        } else {
            Ok(())
        }
    }
}

impl BoxLink for MblSimLink {
    fn send_line(&mut self, line: &str) -> Result<(), RadioError> {
        self.check_open()?;
        self.sent_bytes += line.len() as u64 + 1;
        let t = self.norm.push(&format!("{line}\r"));
        self.feed_text(&t);
        Ok(())
    }

    fn send_raw(&mut self, data: &[u8]) -> Result<(), RadioError> {
        self.check_open()?;
        self.sent_bytes += data.len() as u64;
        let text: String = data.iter().map(|&b| b as char).collect();
        let t = self.norm.push(&text);
        self.feed_text(&t);
        Ok(())
    }

    fn recv(&mut self, wait: Duration) -> Result<Option<String>, RadioError> {
        if let Some(mut chunk) = self.queue.pop_front() {
            if let Some(limit) = self.cfg.drop_after {
                let room = limit.saturating_sub(self.delivered);
                if chunk.len() > room {
                    let mut cut = room;
                    while !chunk.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    chunk.truncate(cut);
                    self.dropped = true;
                    self.queue.clear();
                    if chunk.is_empty() {
                        return Err(RadioError::Disconnected("Leitung abgebrochen".into()));
                    }
                }
            }
            self.delivered += chunk.len();
            self.recv_bytes += chunk.len() as u64;
            return Ok(Some(chunk));
        }
        if self.dropped {
            return Err(RadioError::Disconnected("Box hat getrennt".into()));
        }
        std::thread::sleep(wait);
        Ok(None)
    }

    fn close(&mut self) {
        self.close_state();
    }

    fn bytes(&self) -> (u64, u64) {
        (self.sent_bytes, self.recv_bytes)
    }

    /// Die Sim liest gesendete Bytes als Latin-1.
    fn charset(&self) -> MailCharset {
        MailCharset::Latin1
    }
}
