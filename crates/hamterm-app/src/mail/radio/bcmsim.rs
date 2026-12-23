//! Simulierte OpenBCM-Box für Tests: antwortet synchron im Format des
//! Mitschnitts vom 05.12.2026 (siehe `docs/protokolle/openbcm-benutzer.md`).

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::link::{BoxLink, LineNormalizer, RadioError};
use super::openbcm::Range;
use crate::settings::MailCharset;

/// Zeile aus 79 `-` zwischen gelesenen Mails.
const SEPARATOR: &str =
    "-------------------------------------------------------------------------------";

#[derive(Clone, Debug)]
struct SimMail {
    number: i64,
    mark: char,
    from: String,
    date: String,
    time: String,
    subject: String,
    body: String,
    id: String,
}

#[derive(Clone, Debug)]
struct SimBoard {
    name: String,
    mails: Vec<SimMail>,
}

/// Eine über `S` abgelegte Nachricht.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SentMail {
    pub to: String,
    pub subject: String,
    /// Text ohne Endmarke; Bytes als Latin-1 gelesen (verlustfrei).
    pub body: String,
    /// Per DIDADIT im Texteingabe-Modus übertragene Datei (Name, Inhalt).
    pub file: Option<(String, Vec<u8>)>,
}

/// Zum Prüfen in Tests: was die Box erhalten hat.
#[derive(Debug, Default)]
pub struct BcmState {
    pub sent: Vec<SentMail>,
    /// Gelöschte Nummern (eigenes Fach oder Rubrik).
    pub erased: Vec<i64>,
    /// Alle Eingabezeilen in der Befehlsphase (und Dialogzeilen).
    pub commands: Vec<String>,
    /// Antwort auf die Challenge.
    pub challenge_answer: Option<String>,
    /// Alle über `send_raw` gesendeten Bytes unverändert.
    pub raw: Vec<u8>,
    pub closed: bool,
}

/// Builder der simulierten Box.
pub struct BcmSim {
    call: String,
    box_call: String,
    personal: Vec<SimMail>,
    boards: Vec<SimBoard>,
    challenge: Option<String>,
    paging: usize,
    drop_after: Option<usize>,
    silent_after: Option<String>,
    unreadable: Vec<i64>,
    /// Persönliche Binärmails: `R` startet DIDADIT (ohne Prompt danach).
    binary: Vec<i64>,
    /// Ordner, in den eine erlaubte DIDADIT-Übertragung die Datei legt.
    binary_dir: Option<std::path::PathBuf>,
    /// Konto mit `ALTER BINMODE` AutoBIN: Binärmails kommen mit Kopfzeile
    /// `#BIN#…` statt DIDADIT.
    autobin: bool,
    node: Option<String>,
    reject: Option<(String, String)>,
    state: Arc<Mutex<BcmState>>,
}

impl BcmSim {
    pub fn new(call: &str, box_call: &str) -> Self {
        BcmSim {
            call: call.to_ascii_uppercase(),
            box_call: box_call.to_ascii_uppercase(),
            personal: vec![],
            boards: vec![],
            challenge: None,
            paging: 0,
            drop_after: None,
            silent_after: None,
            unreadable: vec![],
            binary: vec![],
            binary_dir: None,
            autobin: false,
            node: None,
            reject: None,
            state: Arc::new(Mutex::new(BcmState::default())),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn personal(
        mut self,
        n: i64,
        mark: char,
        from: &str,
        date: &str,
        time: &str,
        subject: &str,
        body: &str,
        mid: &str,
    ) -> Self {
        self.personal.push(SimMail {
            number: n,
            mark,
            from: from.to_ascii_uppercase(),
            date: date.into(),
            time: time.into(),
            subject: subject.into(),
            body: body.into(),
            id: mid.into(),
        });
        self
    }

    #[allow(clippy::too_many_arguments)]
    pub fn board(
        mut self,
        name: &str,
        n: i64,
        from: &str,
        date: &str,
        subject: &str,
        body: &str,
        bid: &str,
    ) -> Self {
        let mail = SimMail {
            number: n,
            mark: ' ',
            from: from.to_ascii_uppercase(),
            date: date.into(),
            time: "00:00".into(),
            subject: subject.into(),
            body: body.into(),
            id: bid.into(),
        };
        let name = name.to_ascii_uppercase();
        match self.boards.iter_mut().find(|b| b.name == name) {
            Some(b) => b.mails.push(mail),
            None => self.boards.push(SimBoard {
                name,
                mails: vec![mail],
            }),
        }
        self
    }

    /// Challenge vor dem Login (die Antwort wird nur aufgezeichnet).
    pub fn challenge(mut self, pw: &str) -> Self {
        self.challenge = Some(pw.into());
        self
    }

    /// Seitenumbruch `+?>` nach so vielen Ausgabezeilen (0 = aus).
    pub fn paging(mut self, lines: usize) -> Self {
        self.paging = lines;
        self
    }

    /// Nach so vielen gelieferten Bytes bricht die Leitung ab.
    pub fn drop_after_bytes(mut self, n: usize) -> Self {
        self.drop_after = Some(n);
        self
    }

    /// `S <to>` an diesen Empfänger lehnt die Box sofort mit `text` ab.
    pub fn reject(mut self, to: &str, text: &str) -> Self {
        self.reject = Some((to.to_ascii_uppercase(), text.into()));
        self
    }

    /// Persönliche Mail `n` ist eine Binärmail: `R` startet wie die echte
    /// Box eine DIDADIT-Übertragung und wartet dann (kein Prompt).
    pub fn binary(mut self, n: i64) -> Self {
        self.binary.push(n);
        self
    }

    /// Erlaubt die Leitung DIDADIT (`set_binary`), „überträgt“ die Box eine
    /// Binärmail `n` als Datei `bild<n>.png` (Inhalt `PNG-<n>`) in `dir` und
    /// meldet sich danach mit dem Prompt.
    pub fn binary_dir(mut self, dir: &std::path::Path) -> Self {
        self.binary_dir = Some(dir.to_path_buf());
        self
    }

    /// Binärmails per AutoBIN statt DIDADIT (Konto mit `ALTER BINMODE`
    /// AutoBIN): Kopfzeile `#BIN#<Länge>#|<CRC>#<Name>`, danach wartet die
    /// Box auf `#OK#`.
    pub fn autobin(mut self) -> Self {
        self.autobin = true;
        self
    }

    /// Persönliche Mail `n` steht in der Liste, fehlt aber in jeder
    /// Antwort auf `R` (unlesbar).
    pub fn unreadable(mut self, n: i64) -> Self {
        self.unreadable.push(n);
        self
    }

    /// Nach einer Eingabezeile (Befehl oder Dialogzeile, z. B. `/EX`) mit
    /// diesem Anfang antwortet die Box nie mehr.
    pub fn silent_after(mut self, cmd_prefix: &str) -> Self {
        self.silent_after = Some(cmd_prefix.to_ascii_uppercase());
        self
    }

    /// Die Box wurde über einen Knoten erreicht: das erste `Q` führt zurück
    /// zum Knoten (Prompt `=>`), erst dessen `Q` trennt.
    pub fn behind_node(mut self, node: &str) -> Self {
        self.node = Some(node.to_ascii_uppercase());
        self
    }

    /// Rubrikbeiträge bis einschließlich Nummer `upto` sind abgelaufen.
    pub fn expire(mut self, board: &str, upto: i64) -> Self {
        let name = board.to_ascii_uppercase();
        for b in self.boards.iter_mut().filter(|b| b.name == name) {
            b.mails.retain(|m| m.number > upto);
        }
        self
    }

    /// Reorganisation der Box (z. B. nach `E` oder abgelaufenen Beiträgen):
    /// eigenes Fach und jede Rubrik werden lückenlos ab 1 neu nummeriert.
    pub fn reorg(mut self) -> Self {
        let renumber = |v: &mut Vec<SimMail>| {
            v.sort_by_key(|m| m.number);
            for (i, m) in v.iter_mut().enumerate() {
                m.number = i as i64 + 1;
            }
        };
        renumber(&mut self.personal);
        for b in &mut self.boards {
            renumber(&mut b.mails);
        }
        self
    }

    pub fn state(&self) -> Arc<Mutex<BcmState>> {
        self.state.clone()
    }

    pub fn link(self) -> SimLink {
        let next_new = self.personal.iter().map(|m| m.number).max().unwrap_or(0) + 1;
        let mut l = SimLink {
            queue: VecDeque::new(),
            mode: Mode::Command,
            dir: self.call.clone(),
            inbuf: String::new(),
            norm: LineNormalizer::default(),
            delivered: 0,
            dropped: false,
            silent: false,
            sent_bytes: 0,
            recv_bytes: 0,
            next_new,
            binary_on: false,
            transfer: None,
            cfg: self,
        };
        if l.cfg.challenge.is_some() {
            l.queue
                .push_back(format!("{}>  12 11 19 10 13\n", l.cfg.box_call));
            l.mode = Mode::AwaitChallenge;
        } else {
            l.login();
        }
        l
    }
}

enum Mode {
    AwaitChallenge,
    Node,
    Command,
    Paging {
        rest: VecDeque<String>,
    },
    SendSubject {
        to: String,
    },
    SendText {
        to: String,
        subject: String,
        lines: Vec<String>,
    },
}

/// Leitung zur simulierten Box.
pub struct SimLink {
    cfg: BcmSim,
    queue: VecDeque<String>,
    mode: Mode,
    dir: String,
    inbuf: String,
    norm: LineNormalizer,
    delivered: usize,
    dropped: bool,
    silent: bool,
    sent_bytes: u64,
    recv_bytes: u64,
    next_new: i64,
    binary_on: bool,
    transfer: Option<crate::TransferInfo>,
}

fn parse_range(arg: Option<&str>) -> Option<Range> {
    let a = arg?;
    if let Some(k) = a.strip_prefix('-') {
        return k.parse().ok().map(Range::Last);
    }
    if let Some(n) = a.strip_suffix('-') {
        return n.parse().ok().map(Range::From);
    }
    if let Some((x, y)) = a.split_once('-') {
        return Some(Range::Span(x.parse().ok()?, y.parse().ok()?));
    }
    a.parse().ok().map(Range::One)
}

fn select(mails: &[SimMail], range: Option<Range>) -> Vec<SimMail> {
    let mut sorted = mails.to_vec();
    sorted.sort_by_key(|m| m.number);
    match range {
        None => sorted,
        Some(Range::Last(k)) => {
            let skip = sorted.len().saturating_sub(k as usize);
            sorted.split_off(skip)
        }
        Some(Range::From(n)) => sorted.into_iter().filter(|m| m.number >= n).collect(),
        Some(Range::Span(a, b)) => sorted
            .into_iter()
            .filter(|m| m.number >= a && m.number <= b)
            .collect(),
        Some(Range::One(n)) => sorted.into_iter().filter(|m| m.number == n).collect(),
    }
}

/// `05.12.26` + `00:17` -> `261205/0017z`.
/// Text einer Binärmail vor der DIDADIT-Ankündigung, mit Zeilenende.
fn bin_text(body: &str) -> String {
    if body.is_empty() || body.ends_with('\n') {
        body.to_string()
    } else {
        format!("{body}\n")
    }
}

fn sent_stamp(date: &str, time: &str) -> String {
    let p: Vec<&str> = date.split('.').collect();
    if p.len() == 3 {
        format!("{}{}{}/{}z", p[2], p[1], p[0], time.replace(':', ""))
    } else {
        format!("000000/{}z", time.replace(':', ""))
    }
}

fn body_lines(body: &str) -> Vec<&str> {
    if body.is_empty() {
        vec![]
    } else {
        body.split('\n').collect()
    }
}

impl SimLink {
    fn prompt(&self) -> String {
        format!("1({})-->", self.dir)
    }

    fn box_full(&self) -> String {
        format!("{}.#OE2.AUT.EU", self.cfg.box_call)
    }

    fn login(&mut self) {
        let mut out = format!(
            "OpenBCM V1.13-39-g3c61 (Linux)\nWichtige Befehle: D L R S E Q\nHallo Mike, letzter Login 04.12.2026 21:15:02z\n{}",
            self.dir_text_personal(Some(Range::Last(5)))
        );
        out.push_str(&self.prompt());
        self.queue.push_back(out);
        self.mode = Mode::Command;
    }

    fn dir_text_personal(&self, range: Option<Range>) -> String {
        // Leeres Fach (bzw. nichts im Bereich): wie OpenBCM nur der Hinweis,
        // ohne Inhaltsverzeichnis (Mitschnitt, fixtures/openbcm/errors.txt).
        if select(&self.cfg.personal, range).is_empty() {
            return format!(
                "\nFuer {} @ {} ist keine Nachricht gespeichert.\n",
                self.cfg.call,
                self.box_full()
            );
        }
        let mut s = format!(
            "\nInhaltsverzeichnis fuer {} @ {}:\n",
            self.cfg.call,
            self.box_full()
        );
        for m in select(&self.cfg.personal, range) {
            s.push_str(&format!(
                "{:>4}{} {:<6} {} {} {:>4} #999 @{} {}\n",
                m.number,
                m.mark,
                m.from,
                m.date,
                m.time,
                body_lines(&m.body).len(),
                self.cfg.box_call,
                m.subject
            ));
        }
        s
    }

    fn dir_text_board(&self, b: &SimBoard, range: Option<Range>) -> String {
        let short = b.name.rsplit('/').next().unwrap_or(&b.name);
        let mut s = format!(
            "\nInhaltsverzeichnis fuer {}:\nSimulierte Rubrik ({short})\n",
            b.name
        );
        for m in select(&b.mails, range) {
            s.push_str(&format!(
                "{:>4}  {:<6} > {:<9}{}{:>5} #999 @OE     {}\n",
                m.number,
                m.from,
                short,
                m.date,
                body_lines(&m.body).len(),
                m.subject
            ));
        }
        s
    }

    /// `Some(None)` = eigenes Fach, `Some(Some(i))` = Rubrik `i`.
    fn resolve(&self, arg: &str) -> Option<Option<usize>> {
        let a = arg.to_ascii_uppercase();
        let a = a.split('@').next().unwrap_or("");
        if a == self.cfg.call {
            return Some(None);
        }
        self.cfg
            .boards
            .iter()
            .position(|b| b.name == a || b.name.rsplit('/').next() == Some(a))
            .map(Some)
    }

    fn unknown_dir(&self, arg: &str) -> String {
        format!("Fuer {arg} ist kein Verzeichnis eingerichtet.\nKeine Nachricht gefunden.\n")
    }

    fn head_text(&self, m: &SimMail, to: &str, bulletin: bool, read: bool, own: bool) -> String {
        let lines = body_lines(&m.body);
        let at = self.box_full();
        let mut s = format!(
            "{} > {}   {} {}z {} Lines {} Bytes #999 (0) @ {}\n",
            m.from,
            to,
            m.date,
            m.time,
            lines.len(),
            m.body.len(),
            at
        );
        s.push_str(&format!(
            "{} : {}\n",
            if bulletin { "BID" } else { "MID" },
            m.id
        ));
        if read {
            s.push_str(&format!("Read: {}\n", self.cfg.call));
        }
        s.push_str(&format!(
            "Subj: {}\nPath: {}\n",
            m.subject, self.cfg.box_call
        ));
        s.push_str(&format!(
            "Sent: {} @:{} [Sim] obcm1.08\nFrom: {} @ {}\nTo:   {} @ {}\nX-Info: Sent with login password\n\n",
            sent_stamp(&m.date, &m.time),
            at,
            m.from,
            at,
            to,
            if own { at.as_str() } else { "OE" }
        ));
        s
    }

    fn do_read(&mut self, arg: &str, range: Option<Range>) -> String {
        let Some(target) = self.resolve(arg) else {
            return self.unknown_dir(arg);
        };
        let mails = match target {
            None => &self.cfg.personal,
            Some(i) => &self.cfg.boards[i].mails,
        };
        let mut sel = select(mails, range);
        if target.is_none() {
            sel.retain(|m| !self.cfg.unreadable.contains(&m.number));
        }
        if sel.is_empty() {
            return "Keine Nachricht gefunden.\n".into();
        }
        self.dir = match target {
            None => self.cfg.call.clone(),
            Some(i) => self.cfg.boards[i].name.clone(),
        };
        let mut s = String::from("\n");
        for (k, m) in sel.iter().enumerate() {
            if k > 0 {
                s.push_str(SEPARATOR);
                s.push('\n');
            }
            match target {
                None => {
                    let to = self.cfg.call.clone();
                    s.push_str(&self.head_text(m, &to, false, m.mark != ')', true));
                }
                Some(i) => {
                    let name = &self.cfg.boards[i].name;
                    let short = name.rsplit('/').next().unwrap_or("").to_string();
                    s.push_str(&self.head_text(m, &short, true, false, false));
                }
            }
            for l in body_lines(&m.body) {
                s.push_str(l);
                s.push('\n');
            }
            s.push('\n');
        }
        if target.is_none() {
            for m in &mut self.cfg.personal {
                if m.mark == ')' && sel.iter().any(|x| x.number == m.number) {
                    m.mark = 'R';
                }
            }
        }
        s
    }

    fn do_erase(&mut self, arg: &str, n: Option<i64>) -> String {
        let Some(target) = self.resolve(arg) else {
            return self.unknown_dir(arg);
        };
        let Some(n) = n else {
            return "Keine Nachricht gefunden.\n".into();
        };
        let list = match target {
            None => &mut self.cfg.personal,
            Some(i) => &mut self.cfg.boards[i].mails,
        };
        match list.iter().position(|m| m.number == n) {
            Some(p) => {
                list.remove(p);
                self.cfg.state.lock().unwrap().erased.push(n);
                "Nachricht wird geloescht.\n".into()
            }
            None => "Keine Nachricht gefunden.\n".into(),
        }
    }

    /// Ausgabe (ohne Prompt) liefern, ggf. seitenweise.
    fn emit(&mut self, text: String) {
        let n = self.cfg.paging;
        let mut rest: VecDeque<String> = text.split_inclusive('\n').map(str::to_string).collect();
        if n == 0 || rest.len() <= n {
            self.emit_all(text);
            return;
        }
        let first: String = rest.drain(..n).collect();
        self.queue.push_back(format!("{first}+?>"));
        self.mode = Mode::Paging { rest };
    }

    fn emit_all(&mut self, text: String) {
        let p = self.prompt();
        self.queue.push_back(format!("{text}{p}"));
    }

    fn command(&mut self, line: &str) {
        self.cfg
            .state
            .lock()
            .unwrap()
            .commands
            .push(line.to_string());
        let words: Vec<&str> = line.split_whitespace().collect();
        let own = self.cfg.call.clone();
        let Some(cmd) = words.first().map(|w| w.to_ascii_uppercase()) else {
            self.emit_all(String::new());
            return;
        };
        let arg = words.get(1).copied().unwrap_or(&own).to_string();
        let range = parse_range(words.get(2).copied());
        match cmd.as_str() {
            "D" | "L" => {
                let text = match self.resolve(&arg) {
                    None => self.unknown_dir(&arg),
                    Some(None) => {
                        self.dir = own;
                        self.dir_text_personal(range)
                    }
                    Some(Some(i)) => {
                        let b = self.cfg.boards[i].clone();
                        self.dir = b.name.clone();
                        self.dir_text_board(&b, range)
                    }
                };
                self.emit(text);
            }
            "R" => {
                let bin = match range {
                    Some(Range::One(n)) if self.cfg.binary.contains(&n) => self
                        .resolve(&arg)
                        .flatten()
                        .is_none()
                        .then(|| self.cfg.personal.iter().find(|m| m.number == n).cloned())
                        .flatten(),
                    _ => None,
                };
                match bin {
                    Some(m) => {
                        let to = self.cfg.call.clone();
                        let head = self.head_text(&m, &to, false, true, true);
                        match self.cfg.binary_dir.clone().filter(|_| self.binary_on) {
                            Some(dir) => {
                                let name = format!("bild{}.png", m.number);
                                let path = dir.join(&name);
                                let data = format!("PNG-{}", m.number).into_bytes();
                                std::fs::write(&path, &data).unwrap();
                                self.transfer = Some(crate::TransferInfo {
                                    protocol: if self.cfg.autobin {
                                        crate::TransferProtocol::AutoBin
                                    } else {
                                        crate::TransferProtocol::Didadit
                                    },
                                    direction: crate::TransferDirection::Rx,
                                    name,
                                    path: path.to_string_lossy().into_owned(),
                                    size: data.len() as u64,
                                    done: data.len() as u64,
                                    state: crate::TransferState::Done,
                                    crc_ok: Some(true),
                                    message: None,
                                    resumable: false,
                                    incomplete: None,
                                });
                                // Wie OpenBCM (Mitschnitt 05.12.2026): Text der Mail,
                                // Ankündigung, Übertragung, Erfolgsmeldung, Prompt.
                                let body = bin_text(&m.body);
                                let len = data.len();
                                self.emit_all(if self.cfg.autobin {
                                    format!("\n{head}{body}\n#BIN#{len}#|1234#bild.png\n\n")
                                } else {
                                    format!(
                                        "\n{head}{body}Starte DIDADIT-Download\n\n#DIDADIT#\n\nDIDADIT-TX OK (1272 bit/s)\n\n"
                                    )
                                });
                            }
                            None if self.cfg.autobin => self.queue.push_back(format!(
                                "\n{head}{}\n#BIN#7#|1234#bild.png\n",
                                bin_text(&m.body)
                            )),
                            None => self.queue.push_back(format!(
                                "\n{head}{}Starte DIDADIT-Download\n\n#DIDADIT#\n\u{1}FILENAME=x.zip\n",
                                bin_text(&m.body)
                            )),
                        }
                    }
                    None => {
                        let text = self.do_read(&arg, range);
                        self.emit(text);
                    }
                }
            }
            "E" => {
                let n = words.get(2).and_then(|w| w.parse().ok());
                let text = self.do_erase(&arg, n);
                self.emit(text);
            }
            "S" => match words.get(1) {
                Some(to)
                    if self
                        .cfg
                        .reject
                        .as_ref()
                        .is_some_and(|(r, _)| to.eq_ignore_ascii_case(r)) =>
                {
                    let text = self.cfg.reject.as_ref().map(|r| r.1.clone());
                    self.emit(format!("\n{}\n", text.unwrap_or_default()));
                }
                Some(to) => {
                    self.mode = Mode::SendSubject {
                        to: to.to_ascii_uppercase(),
                    };
                    self.queue.push_back("Titel >".into());
                }
                None => self.emit("Empfaenger fehlt.\n".into()),
            },
            "Q" => match self.cfg.node.clone() {
                Some(node) => {
                    self.queue
                        .push_back(format!("\n*** reconnected to {node}\n=>"));
                    self.mode = Mode::Node;
                }
                None => {
                    self.queue.push_back("73!\n".into());
                    self.close_state();
                }
            },
            _ => self.emit("Unbekannter Befehl.\n".into()),
        }
    }

    fn close_state(&mut self) {
        self.cfg.state.lock().unwrap().closed = true;
        self.dropped = true;
    }

    fn feed_line(&mut self, line: &str) {
        if let Some(p) = &self.cfg.silent_after {
            if line.to_ascii_uppercase().starts_with(p.as_str()) {
                self.silent = true;
            }
        }
        if self.silent {
            self.cfg
                .state
                .lock()
                .unwrap()
                .commands
                .push(line.to_string());
            return;
        }
        match std::mem::replace(&mut self.mode, Mode::Command) {
            Mode::AwaitChallenge => {
                self.cfg.state.lock().unwrap().challenge_answer = Some(line.to_string());
                self.login();
            }
            Mode::Command => self.command(line),
            Mode::Node => {
                self.cfg
                    .state
                    .lock()
                    .unwrap()
                    .commands
                    .push(line.to_string());
                if line.trim().eq_ignore_ascii_case("Q") {
                    self.queue.push_back("\n73!\n".into());
                    self.close_state();
                } else {
                    self.queue.push_back("=>".into());
                    self.mode = Mode::Node;
                }
            }
            Mode::Paging { mut rest } => {
                self.cfg
                    .state
                    .lock()
                    .unwrap()
                    .commands
                    .push(line.to_string());
                match line.trim().to_ascii_uppercase().as_str() {
                    "C" => {
                        let all: String = rest.drain(..).collect();
                        self.emit_all(all);
                    }
                    "" => {
                        let n = self.cfg.paging.min(rest.len());
                        let page: String = rest.drain(..n).collect();
                        if rest.is_empty() {
                            self.emit_all(page);
                        } else {
                            self.queue.push_back(format!("{page}+?>"));
                            self.mode = Mode::Paging { rest };
                        }
                    }
                    "Q" | "B" => {
                        self.queue.push_back("73!\n".into());
                        self.close_state();
                    }
                    _ => self.emit_all("Abbruch.\n".into()),
                }
            }
            Mode::SendSubject { to } => {
                self.queue.push_back(format!(
                    "Nachricht fuer {to} @ {} (Mike) senden,\nBeenden mit NNNN oder /EX oder CTRL-Z, Abbruch mit /AB oder CTRL-X:\n",
                    self.box_full()
                ));
                self.mode = Mode::SendText {
                    to,
                    subject: line.to_string(),
                    lines: vec![],
                };
            }
            Mode::SendText {
                to,
                subject,
                mut lines,
            } => {
                let up = line.trim_end().to_ascii_uppercase();
                let marker = if up == "/EX" {
                    Some(3)
                } else if up.ends_with("***END") {
                    Some(6)
                } else if up.ends_with("NNNN") {
                    Some(4)
                } else if line.contains('\u{1a}') {
                    Some(1)
                } else {
                    None
                };
                if up == "/AB" || line.contains('\u{18}') {
                    self.emit_all("\nAbgebrochen.\n".into());
                } else if let Some(cut) = marker {
                    let t = line.trim_end();
                    let keep = t.get(..t.len().saturating_sub(cut)).unwrap_or("");
                    if !keep.trim().is_empty() {
                        lines.push(keep.to_string());
                    }
                    self.finish_send(to, subject, lines, None);
                } else {
                    lines.push(line.to_string());
                    self.mode = Mode::SendText { to, subject, lines };
                }
            }
        }
    }

    fn finish_send(
        &mut self,
        to: String,
        subject: String,
        lines: Vec<String>,
        file: Option<(String, Vec<u8>)>,
    ) {
        let n = lines.len();
        let size = file.as_ref().map(|(_, d)| d.len());
        let body = lines.join("\n");
        let mut st = self.cfg.state.lock().unwrap();
        let number = if to == self.cfg.call {
            let num = self.next_new;
            self.next_new += 1;
            self.cfg.personal.push(SimMail {
                number: num,
                mark: ')',
                from: self.cfg.call.clone(),
                date: "05.12.26".into(),
                time: "12:00".into(),
                subject: subject.clone(),
                body: body.clone(),
                id: format!("SIM{num}"),
            });
            num
        } else {
            st.sent.iter().filter(|s| s.to == to).count() as i64 + 1
        };
        st.sent.push(SentMail {
            to: to.clone(),
            subject,
            body,
            file,
        });
        drop(st);
        // Mit Datei wie OpenBCM (Mitschnitt 05.12.2026): Meldung der
        // Übertragung, dann Bytes und Zeilen.
        let head = match size {
            Some(b) => format!(
                "\nDIDADIT-RX OK (4208 bit/s)\n\nDIDADIT-RX OK 48628/BDF4h, 4208 bit/s\n{b} Bytes, "
            ),
            None => "\n".to_string(),
        };
        self.emit_all(format!(
            "{head}{n} Zeilen fuer {to} @ {} ({number}) gespeichert.\n",
            self.cfg.box_call
        ));
    }

    /// Nimmt Text entgegen (bereits normalisiert, `\n` als Zeilenende).
    fn feed_text(&mut self, text: &str) {
        self.inbuf.push_str(text);
        while let Some(i) = self.inbuf.find('\n') {
            let line: String = self.inbuf.drain(..=i).collect();
            self.feed_line(line.trim_end_matches('\n'));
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

impl BoxLink for SimLink {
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
        self.cfg.state.lock().unwrap().raw.extend_from_slice(data);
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

    fn set_binary(&mut self, on: bool) -> Result<(), RadioError> {
        self.binary_on = on;
        if on {
            self.transfer = None;
        }
        Ok(())
    }

    fn transfer(&self) -> Option<crate::TransferInfo> {
        self.transfer.clone()
    }

    /// Im Texteingabe-Modus nimmt die Box die Datei als Binärmail an (wie
    /// OpenBCM), sonst bleibt die Übertragung ohne Antwort.
    fn send_file(&mut self, path: &std::path::Path) -> Result<(), RadioError> {
        self.check_open()?;
        let data = std::fs::read(path).map_err(|e| RadioError::Io(e.to_string()))?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.sent_bytes += data.len() as u64;
        self.transfer = Some(crate::TransferInfo {
            protocol: crate::TransferProtocol::Didadit,
            direction: crate::TransferDirection::Tx,
            name: name.clone(),
            path: path.to_string_lossy().into_owned(),
            size: data.len() as u64,
            done: data.len() as u64,
            state: crate::TransferState::Done,
            crc_ok: None,
            message: None,
            resumable: false,
            incomplete: None,
        });
        if let Mode::SendText { to, subject, lines } =
            std::mem::replace(&mut self.mode, Mode::Command)
        {
            self.finish_send(to, subject, lines, Some((name, data)));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Instant;

    use super::super::link::Dialog;
    use super::super::openbcm::*;
    use super::*;

    const IDLE: Duration = Duration::from_millis(300);

    fn sim() -> BcmSim {
        BcmSim::new("OE2WAO", "OE0BOX")
            .personal(
                3,
                ')',
                "OE5ZYX",
                "29.11.26",
                "16:38",
                "Testnachricht",
                "Dies ist ein Test.\nZweite Zeile.",
                "TB[OE0BOX01Z",
            )
            .personal(
                4,
                'R',
                "OE5ZYX",
                "30.11.26",
                "09:05",
                "Zwei",
                "Oben\n-------------------------------------------------------------------------------\nUnten",
                "TB[OE0BOX02Z",
            )
            .board(
                "VEREINE/OEVSV",
                74,
                "OE5ZYW",
                "10.09.24",
                "Ausser Betrieb",
                "Text der Rubrik.",
                "A9YOE0BOX00W",
            )
    }

    #[test]
    fn sim_dir_read_erase_send_roundtrip() {
        let s = sim();
        let state = s.state();
        let mut link = s.link();
        let abort = AtomicBool::new(false);
        let mut d = Dialog::new(&mut link, &abort);
        let (login, dir) = d.wait_prompt(IDLE).unwrap();
        assert_eq!(dir, "OE2WAO");
        assert!(login.contains("OpenBCM V1.13"));

        let (out, _) = d.command("D OE2WAO -5").unwrap();
        let DirResult::Entries { dir, entries } = parse_dir(&out) else {
            panic!("{out}")
        };
        assert_eq!(dir, "OE2WAO");
        assert_eq!(entries.len(), 2);
        assert_eq!((entries[0].number, entries[0].mark), (3, ')'));
        assert_eq!(entries[0].subject, "Testnachricht");
        assert_eq!(entries[0].lines, 2);

        let (out, _) = d.command("D VEREINE/OEVSV -5").unwrap();
        let DirResult::Entries { dir, entries } = parse_dir(&out) else {
            panic!("{out}")
        };
        assert_eq!(dir, "VEREINE/OEVSV");
        assert_eq!(entries[0].number, 74);
        assert_eq!(entries[0].to.as_deref(), Some("OEVSV"));

        let (out, pdir) = d.command("R OE2WAO 3").unwrap();
        assert_eq!(pdir, "OE2WAO");
        let mails = parse_read(&out);
        assert_eq!(mails.len(), 1);
        assert_eq!(mails[0].subject, "Testnachricht");
        assert_eq!(mails[0].body, "Dies ist ein Test.\nZweite Zeile.");
        assert_eq!(mails[0].bid, "TB[OE0BOX01Z");
        assert!(!out.contains("Read:"));
        assert!(out.contains("Path: OE0BOX\nSent: "));
        assert!(out.contains("X-Info: Sent with login password\n\n"));
        assert_eq!(mails[0].header_lines.len(), 7);
        // zweites Lesen: jetzt als gelesen
        let (out, _) = d.command("R OE2WAO 3-").unwrap();
        assert!(out.contains("Read: OE2WAO"));
        let mails = parse_read(&out);
        assert_eq!(mails.len(), 2);
        assert!(mails[1].body.contains("-----"));
        assert_eq!(mails[1].body.lines().count(), 3);

        let (out, _) = d.command("R VEREINE/OEVSV 74").unwrap();
        let m = parse_read(&out);
        assert!(m[0].bulletin);
        assert_eq!(m[0].bid, "A9YOE0BOX00W");

        let (out, _) = d.command("E OE2WAO 3").unwrap();
        assert_eq!(parse_erase(&out), EraseOutcome::Erased);
        let (out, _) = d.command("E OE2WAO 3").unwrap();
        assert_eq!(parse_erase(&out), EraseOutcome::NotFound);
        let (out, _) = d.command("D XYZ").unwrap();
        assert_eq!(parse_dir(&out), DirResult::Unknown);

        d.send(&cmd_send("OE2WAO")).unwrap();
        let t = d.wait_for(&title_prompt, IDLE).unwrap();
        assert!(t.ends_with("Titel >"));
        d.send("Hallo").unwrap();
        let t = d.wait_for(&text_prompt, IDLE).unwrap();
        assert!(t.contains("Nachricht fuer OE2WAO @ OE0BOX.#OE2.AUT.EU"));
        d.send("Zeile eins").unwrap();
        d.send("Zeile zwei").unwrap();
        d.send("/EX").unwrap();
        let (out, _) = d.wait_prompt(IDLE).unwrap();
        assert!(out.contains("2 Zeilen fuer OE2WAO @ OE0BOX (5) gespeichert."));
        assert_eq!(parse_send_result(&out), SendOutcome::Stored { number: 5 });

        let st = state.lock().unwrap();
        assert_eq!(st.erased, vec![3]);
        assert_eq!(st.sent.len(), 1);
        assert_eq!(st.sent[0].subject, "Hallo");
        assert_eq!(st.sent[0].body, "Zeile eins\nZeile zwei");
        assert!(st.commands.iter().any(|c| c == "E OE2WAO 3"));
    }

    #[test]
    fn quit_answers_73_and_closes() {
        let s = sim();
        let state = s.state();
        let mut link = s.link();
        let abort = AtomicBool::new(false);
        let mut d = Dialog::new(&mut link, &abort);
        d.wait_prompt(IDLE).unwrap();
        d.send("Q").unwrap();
        let t = d.wait_for(&|b| b.contains("73!"), IDLE).unwrap();
        assert!(t.contains("73!"));
        assert!(state.lock().unwrap().closed);
        let err = d.wait_prompt(IDLE).unwrap_err();
        assert!(matches!(err, RadioError::Disconnected(_)));
    }

    #[test]
    fn quit_behind_node_returns_to_node_prompt() {
        let s = sim().behind_node("OE0NOD");
        let state = s.state();
        let mut link = s.link();
        let abort = AtomicBool::new(false);
        let mut d = Dialog::new(&mut link, &abort);
        d.wait_prompt(IDLE).unwrap();
        d.send("Q").unwrap();
        let t = d.wait_for(&|b| b.ends_with("=>"), IDLE).unwrap();
        assert_eq!(t, "\n*** reconnected to OE0NOD\n=>");
        assert!(!state.lock().unwrap().closed);
        d.send("Q").unwrap();
        let t = d.wait_for(&|b| b.contains("73!"), IDLE).unwrap();
        assert_eq!(t, "\n73!\n");
        assert!(state.lock().unwrap().closed);
    }

    #[test]
    fn send_accepts_nnnn_and_raw_bytes_exact() {
        let s = sim();
        let state = s.state();
        let mut link = s.link();
        let abort = AtomicBool::new(false);
        let mut d = Dialog::new(&mut link, &abort);
        d.wait_prompt(IDLE).unwrap();
        d.send("S OE1ABC @ OE9BOX").unwrap();
        d.wait_for(&title_prompt, IDLE).unwrap();
        d.send("Bin").unwrap();
        d.wait_for(&text_prompt, IDLE).unwrap();
        d.send_raw(b"\xe4\xf6 #BIN#\r\nNNNN\r").unwrap();
        let (out, _) = d.wait_prompt(IDLE).unwrap();
        assert_eq!(parse_send_result(&out), SendOutcome::Stored { number: 1 });
        let st = state.lock().unwrap();
        assert_eq!(st.raw, b"\xe4\xf6 #BIN#\r\nNNNN\r");
        assert_eq!(st.sent[0].body, "\u{e4}\u{f6} #BIN#");
    }

    #[test]
    fn dialog_answers_paging() {
        let s = sim().paging(3);
        let state = s.state();
        let mut link = s.link();
        let abort = AtomicBool::new(false);
        let mut d = Dialog::new(&mut link, &abort);
        d.wait_prompt(IDLE).unwrap();
        let (out, _) = d.command("D OE2WAO -5").unwrap();
        assert!(!out.contains("+?>"));
        let DirResult::Entries { entries, .. } = parse_dir(&out) else {
            panic!("{out}")
        };
        assert_eq!(entries.len(), 2);
        assert!(state.lock().unwrap().commands.iter().any(|c| c == "C"));
    }

    #[test]
    fn dialog_times_out_without_data() {
        let s = sim().silent_after("D");
        let mut link = s.link();
        let abort = AtomicBool::new(false);
        let mut d = Dialog::new(&mut link, &abort);
        d.wait_prompt(IDLE).unwrap();
        d.send("D OE2WAO -1").unwrap();
        let err = d.wait_prompt(Duration::from_millis(120)).unwrap_err();
        assert!(matches!(err, RadioError::Timeout(_)));
        assert_eq!(
            err.to_string(),
            "Box antwortet nicht (120 ms ohne Daten bei „D OE2WAO -1“)"
        );
    }

    #[test]
    fn dialog_honours_abort() {
        let s = sim().silent_after("D");
        let mut link = s.link();
        let abort = AtomicBool::new(false);
        let mut d = Dialog::new(&mut link, &abort);
        d.wait_prompt(IDLE).unwrap();
        d.send("D").unwrap();
        abort.store(true, Ordering::Relaxed);
        let t = Instant::now();
        let err = d.wait_prompt(Duration::from_secs(30)).unwrap_err();
        assert_eq!(err, RadioError::Aborted);
        assert!(t.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn drop_after_bytes_cuts_line() {
        let s = sim().drop_after_bytes(40);
        let mut link = s.link();
        let abort = AtomicBool::new(false);
        let mut d = Dialog::new(&mut link, &abort);
        let err = d.wait_prompt(IDLE).unwrap_err();
        assert!(matches!(err, RadioError::Disconnected(_)));
    }

    #[test]
    fn challenge_precedes_login() {
        let s = sim().challenge("geheim");
        let state = s.state();
        let mut link = s.link();
        let abort = AtomicBool::new(false);
        let mut d = Dialog::new(&mut link, &abort);
        let t = d.wait_for(&|b| b.contains("12 11 19 10 13"), IDLE).unwrap();
        assert!(t.starts_with("OE0BOX>"));
        d.send("1 2 3 4 5").unwrap();
        let (_, dir) = d.wait_prompt(IDLE).unwrap();
        assert_eq!(dir, "OE2WAO");
        assert_eq!(
            state.lock().unwrap().challenge_answer.as_deref(),
            Some("1 2 3 4 5")
        );
    }
}
