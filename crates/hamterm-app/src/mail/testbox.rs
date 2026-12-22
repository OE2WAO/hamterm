//! Nachgebaute OpenBCM-Box (POP3, SMTP, NNTP) auf 127.0.0.1 für Tests.
//! Verhalten nach Spec Abschnitt 3; Zeilenende der Box ist `\n`.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::Endpoint;

const POP_BEFORE_SMTP: Duration = Duration::from_secs(300);
const BOXNAME: &str = "BpiM2U-WAO";

struct Article {
    bid: String,
    from: String,
    subject: String,
    date: String,
    body: String,
}

#[derive(Default)]
struct BoxState {
    user: String,
    ttypw: String,
    /// (BID, Rohtext, gelesen)
    mails: Vec<(String, Vec<u8>, bool)>,
    groups: Vec<(String, Vec<Article>)>,
    received: Vec<(String, String, String)>,
    /// Rohbytes der per SMTP empfangenen Daten (ohne Punkt-Verdopplung).
    received_raw: Vec<Vec<u8>>,
    /// DATA-Abschnitt je Mail genau wie auf der Leitung (CRLF, Punkt
    /// verdoppelt, mit der Schlusszeile `.`).
    received_wire: Vec<Vec<u8>>,
    /// POP-before-SMTP immer ablehnen (Zeitfenster abgelaufen).
    pop_window_expired: bool,
    locked: bool,
    session_active: bool,
    pop_login_at: Option<Instant>,
    reject_rcpt: Option<String>,
    /// Text nach DATA annehmen, aber die Bestätigung (250) nie senden und
    /// die Verbindung schließen.
    drop_after_data: bool,
}

pub struct TestBox {
    pub pop3: Endpoint,
    pub smtp: Endpoint,
    pub nntp: Endpoint,
    state: Arc<Mutex<BoxState>>,
    stop: Arc<AtomicBool>,
}

type Handler = fn(Arc<Mutex<BoxState>>, TcpStream);

fn lock(s: &Arc<Mutex<BoxState>>) -> MutexGuard<'_, BoxState> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

fn serve(state: &Arc<Mutex<BoxState>>, stop: &Arc<AtomicBool>, h: Handler) -> Endpoint {
    let l = TcpListener::bind("127.0.0.1:0").expect("TestBox bind");
    let port = l.local_addr().expect("addr").port();
    l.set_nonblocking(true).expect("nonblocking");
    let (state, stop) = (state.clone(), stop.clone());
    std::thread::spawn(move || {
        while !stop.load(Ordering::Relaxed) {
            match l.accept() {
                Ok((s, _)) => {
                    let _ = s.set_nonblocking(false);
                    let st = state.clone();
                    std::thread::spawn(move || h(st, s));
                }
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
    });
    Endpoint::new("127.0.0.1", port)
}

fn put(w: &mut TcpStream, line: &str) -> bool {
    w.write_all(line.as_bytes()).is_ok() && w.write_all(b"\n").is_ok()
}

fn put_bytes_line(w: &mut TcpStream, line: &[u8]) -> bool {
    let mut v = Vec::with_capacity(line.len() + 2);
    if line.first() == Some(&b'.') {
        v.push(b'.');
    }
    v.extend_from_slice(line);
    v.push(b'\n');
    w.write_all(&v).is_ok()
}

/// Rohtext zeilenweise mit Punkt-Verdopplung senden.
fn put_block(w: &mut TcpStream, raw: &[u8]) -> bool {
    let mut lines: Vec<&[u8]> = raw.split(|&b| b == b'\n').collect();
    if lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines.into_iter().all(|l| put_bytes_line(w, l))
}

fn read_cmd(r: &mut BufReader<TcpStream>) -> Option<String> {
    let mut b = Vec::new();
    match r.read_until(b'\n', &mut b) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(String::from_utf8_lossy(&b).trim_end().to_string()),
    }
}

fn latin1_or_utf8(s: &str) -> Vec<u8> {
    if s.chars().all(|c| (c as u32) < 256) {
        s.chars().map(|c| c as u32 as u8).collect()
    } else {
        s.as_bytes().to_vec()
    }
}

fn text_of(b: &[u8]) -> String {
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => b.iter().map(|&c| c as char).collect(),
    }
}

fn full_group_name(g: &str) -> String {
    if g.starts_with("ampr.bbs.") {
        g.to_string()
    } else {
        format!("ampr.bbs.{}", g.to_lowercase().replace('/', "."))
    }
}

// ---------------------------------------------------------------- POP3

struct PopSession {
    state: Arc<Mutex<BoxState>>,
    active: bool,
}
impl Drop for PopSession {
    fn drop(&mut self) {
        if self.active {
            lock(&self.state).session_active = false;
        }
    }
}

fn pop3_conn(state: Arc<Mutex<BoxState>>, stream: TcpStream) {
    let Ok(mut w) = stream.try_clone() else {
        return;
    };
    let mut r = BufReader::new(stream);
    if !put(
        &mut w,
        &format!("+OK {BOXNAME} OpenBCM V1.08-5-g2f4a (Linux) POP3 Server <3749594011>"),
    ) {
        return;
    }
    let mut guard = PopSession {
        state: state.clone(),
        active: false,
    };
    let mut user_ok = false;
    let mut slots: Vec<Option<String>> = Vec::new();
    while let Some(line) = read_cmd(&mut r) {
        let mut it = line.splitn(2, ' ');
        let cmd = it.next().unwrap_or("").to_ascii_uppercase();
        let arg = it.next().unwrap_or("").trim().to_string();
        let ok = match cmd.as_str() {
            "USER" => {
                let known = arg.eq_ignore_ascii_case(&lock(&state).user);
                user_ok = known;
                put(&mut w, &format!("+OK Password required for {arg}"))
            }
            "PASS" => {
                let mut st = lock(&state);
                if !user_ok || !arg.eq_ignore_ascii_case(&st.ttypw) {
                    put(&mut w, "-ERR Authorization failed.")
                } else if st.locked || st.session_active {
                    put(&mut w, "-ERR Maildrop allready locked.")
                } else {
                    st.session_active = true;
                    st.pop_login_at = Some(Instant::now());
                    guard.active = true;
                    slots = st.mails.iter().map(|m| Some(m.0.clone())).collect();
                    let bytes: usize = st.mails.iter().map(|m| m.1.len()).sum();
                    let msg = format!(
                        "+OK {} maildrop has {} messages ({} octets).",
                        st.user,
                        slots.len(),
                        bytes
                    );
                    drop(st);
                    put(&mut w, &msg)
                }
            }
            "QUIT" => {
                put(&mut w, "+OK");
                return;
            }
            _ if !guard.active => put(&mut w, "-ERR Unknown command."),
            "NOOP" => put(&mut w, "+OK"),
            "STAT" => {
                let st = lock(&state);
                let live: Vec<&(String, Vec<u8>, bool)> = slots
                    .iter()
                    .flatten()
                    .filter_map(|b| st.mails.iter().find(|m| &m.0 == b))
                    .collect();
                let bytes: usize = live.iter().map(|m| m.1.len()).sum();
                let msg = format!("+OK {} {}", live.len(), bytes);
                drop(st);
                put(&mut w, &msg)
            }
            "LIST" | "UIDL" => {
                let st = lock(&state);
                let mut out = vec![if cmd == "LIST" {
                    "+OK".to_string()
                } else {
                    "+OK ".to_string()
                }];
                for (i, s) in slots.iter().enumerate() {
                    if let Some(bid) = s {
                        if let Some(m) = st.mails.iter().find(|m| &m.0 == bid) {
                            out.push(if cmd == "LIST" {
                                format!("{} {}", i + 1, m.1.len())
                            } else {
                                format!("{} ${}", i + 1, bid)
                            });
                        }
                    }
                }
                drop(st);
                out.push(".".into());
                out.iter().all(|l| put(&mut w, l))
            }
            "RETR" | "TOP" => {
                let n: usize = arg
                    .split_whitespace()
                    .next()
                    .and_then(|x| x.parse().ok())
                    .unwrap_or(0);
                let found = n
                    .checked_sub(1)
                    .and_then(|i| slots.get(i))
                    .and_then(|s| s.clone());
                let raw = found.and_then(|bid| {
                    let mut st = lock(&state);
                    st.mails.iter_mut().find(|m| m.0 == bid).map(|m| {
                        m.2 = true;
                        m.1.clone()
                    })
                });
                match raw {
                    Some(raw) => {
                        put(&mut w, "+OK message follows")
                            && put_block(&mut w, &raw)
                            && put(&mut w, ".")
                    }
                    None => put(&mut w, "-ERR no such message."),
                }
            }
            "DELE" => {
                let n: usize = arg.parse().unwrap_or(0);
                let slot = n.checked_sub(1).and_then(|i| slots.get_mut(i));
                match slot.and_then(|s| s.take()) {
                    Some(bid) => {
                        lock(&state).mails.retain(|m| m.0 != bid);
                        put(&mut w, "+OK message deleted")
                    }
                    None => put(&mut w, "-ERR message not deleted"),
                }
            }
            "RSET" => put(&mut w, "+OK"),
            _ => put(&mut w, "-ERR Unknown command."),
        };
        if !ok {
            return;
        }
    }
}

// ---------------------------------------------------------------- SMTP

fn angle(arg: &str) -> Option<String> {
    let a = arg.find('<')?;
    let b = arg[a..].find('>')? + a;
    Some(arg[a + 1..b].to_string())
}

fn smtp_conn(state: Arc<Mutex<BoxState>>, stream: TcpStream) {
    let Ok(mut w) = stream.try_clone() else {
        return;
    };
    let mut r = BufReader::new(stream);
    if !put(
        &mut w,
        &format!("220 {BOXNAME} OpenBCM Mailbox V1.08-6-g5b69 SMTP Server"),
    ) {
        return;
    }
    let mut from: Option<String> = None;
    let mut rcpts: Vec<String> = Vec::new();
    while let Some(line) = read_cmd(&mut r) {
        let up = line.to_ascii_uppercase();
        let ok = if up.starts_with("EHLO") {
            put(&mut w, "250-Hello, pleased to meet you") && put(&mut w, "250 8BITMIME")
        } else if up.starts_with("HELO") {
            put(&mut w, "250 Hello, pleased to meet you")
        } else if up.starts_with("MAIL") {
            let (user, recent) = {
                let st = lock(&state);
                (
                    st.user.to_uppercase(),
                    !st.pop_window_expired
                        && st
                            .pop_login_at
                            .is_some_and(|t| t.elapsed() < POP_BEFORE_SMTP),
                )
            };
            if recent {
                from = Some(angle(&line).unwrap_or_default());
                rcpts.clear();
                put(&mut w, "250 Sender accepted")
            } else {
                put(&mut w, &format!("500 {user} has to POP before SMTP."))
            }
        } else if up.starts_with("RCPT") {
            // nur in <...>; sonst stillschweigend übergangen
            match angle(&line) {
                Some(a)
                    if lock(&state)
                        .reject_rcpt
                        .as_deref()
                        .is_some_and(|r| r.eq_ignore_ascii_case(&a)) =>
                {
                    put(&mut w, &format!("550 {a}: Recipient rejected"))
                }
                Some(a) => {
                    rcpts.push(a);
                    put(&mut w, "250 Recipient accepted")
                }
                None => put(&mut w, "250 Recipient accepted"),
            }
        } else if up.starts_with("DATA") {
            if rcpts.is_empty() {
                put(&mut w, "451 No valid recipient")
            } else {
                if !put(&mut w, "354 Start mail input; end with <CRLF>.<CRLF>") {
                    return;
                }
                let mut data: Vec<u8> = Vec::new();
                let mut wire: Vec<u8> = Vec::new();
                loop {
                    let mut b = Vec::new();
                    match r.read_until(b'\n', &mut b) {
                        Ok(0) | Err(_) => return,
                        Ok(_) => {}
                    }
                    wire.extend_from_slice(&b);
                    while matches!(b.last(), Some(b'\n') | Some(b'\r')) {
                        b.pop();
                    }
                    if b == b"." {
                        break;
                    }
                    let l = if b.starts_with(b"..") {
                        &b[1..]
                    } else {
                        &b[..]
                    };
                    data.extend_from_slice(l);
                    data.push(b'\n');
                }
                let text = text_of(&data);
                {
                    let mut st = lock(&state);
                    st.received_raw.push(data.clone());
                    st.received_wire.push(wire);
                    for rc in &rcpts {
                        st.received.push((
                            from.clone().unwrap_or_default(),
                            rc.clone(),
                            text.clone(),
                        ));
                    }
                }
                rcpts.clear();
                if lock(&state).drop_after_data {
                    return;
                }
                put(&mut w, "250 Message accepted for delivery")
            }
        } else if up.starts_with("RSET") || up.starts_with("NOOP") {
            rcpts.clear();
            put(&mut w, "250 OK")
        } else if up.starts_with("QUIT") {
            put(&mut w, "221 Bye");
            return;
        } else {
            put(&mut w, "500 Unknown command")
        };
        if !ok {
            return;
        }
    }
}

// ---------------------------------------------------------------- NNTP

fn nntp_conn(state: Arc<Mutex<BoxState>>, stream: TcpStream) {
    let Ok(mut w) = stream.try_clone() else {
        return;
    };
    let mut r = BufReader::new(stream);
    if !put(
        &mut w,
        &format!("200 {BOXNAME} NNTP[auth] Server OpenBCM V1.08-5-g2f4a"),
    ) {
        return;
    }
    let mut current: Option<usize> = None;
    while let Some(line) = read_cmd(&mut r) {
        let mut it = line.splitn(2, ' ');
        let cmd = it.next().unwrap_or("").to_ascii_uppercase();
        let arg = it.next().unwrap_or("").trim().to_string();
        let ok = match cmd.as_str() {
            "MODE" => put(&mut w, "480 Authorization required"),
            "LIST" => {
                let st = lock(&state);
                let mut out = vec!["215 Newsgroups in form \"group high low flags\".".to_string()];
                for (name, arts) in &st.groups {
                    out.push(format!("{name} {} 1 y", arts.len()));
                }
                drop(st);
                out.push(".".into());
                out.iter().all(|l| put(&mut w, l))
            }
            "GROUP" => {
                let st = lock(&state);
                match st
                    .groups
                    .iter()
                    .position(|g| g.0.eq_ignore_ascii_case(&arg))
                {
                    Some(i) => {
                        current = Some(i);
                        let c = st.groups[i].1.len();
                        let name = st.groups[i].0.clone();
                        drop(st);
                        put(&mut w, &format!("211 {c} 1 {c} {name}"))
                    }
                    None => {
                        drop(st);
                        put(&mut w, "411 Invalid group name.")
                    }
                }
            }
            "XOVER" => {
                let Some(gi) = current else {
                    if !put(&mut w, "412 No newsgroup selected") {
                        return;
                    }
                    continue;
                };
                let (a, b) = arg.split_once('-').unwrap_or((arg.as_str(), ""));
                let a: usize = a.parse().unwrap_or(1);
                let b: Option<usize> = b.parse().ok();
                let mut out = vec!["224 data follows".to_string()];
                if let Some(b) = b {
                    let st = lock(&state);
                    for (i, art) in st.groups[gi].1.iter().enumerate() {
                        let n = i + 1;
                        if n >= a && n <= b {
                            out.push(format!(
                                "{n}\t{}\t{}\t{}\t<{}@{BOXNAME}>\t{BOXNAME}\t{}\t{}\tXref: {BOXNAME} {}:{n}",
                                art.subject,
                                art.from,
                                art.date,
                                art.bid,
                                art.body.len(),
                                art.body.lines().count(),
                                st.groups[gi].0
                            ));
                        }
                    }
                }
                // offener Bereich `a-`: die echte Box liefert nichts
                out.push(".".into());
                let bytes: Vec<u8> = out
                    .iter()
                    .flat_map(|l| {
                        let mut v = latin1_or_utf8(l);
                        v.push(b'\n');
                        v
                    })
                    .collect();
                w.write_all(&bytes).is_ok()
            }
            "ARTICLE" => {
                let Some(gi) = current else {
                    if !put(&mut w, "412 No newsgroup selected") {
                        return;
                    }
                    continue;
                };
                let n: usize = arg.parse().unwrap_or(0);
                let art = {
                    let st = lock(&state);
                    n.checked_sub(1).and_then(|i| {
                        st.groups[gi].1.get(i).map(|a| {
                            (
                                a.bid.clone(),
                                a.from.clone(),
                                a.subject.clone(),
                                a.date.clone(),
                                a.body.clone(),
                                st.groups[gi].0.clone(),
                            )
                        })
                    })
                };
                match art {
                    Some((bid, from, subject, date, body, group)) => {
                        let head = format!(
                            "From: {from}\nSubject: {subject}\nDate: {date}\nMessage-ID: <{bid}@{BOXNAME}>\nNewsgroups: {group}\n\n"
                        );
                        put(
                            &mut w,
                            &format!("220 {n} <{bid}@{BOXNAME}> article follows"),
                        ) && put_block(&mut w, &latin1_or_utf8(&head))
                            && put_block(&mut w, &latin1_or_utf8(&body))
                            && put(&mut w, "")
                            && put(&mut w, ".")
                    }
                    None => put(&mut w, "423 No such article"),
                }
            }
            "QUIT" => {
                put(&mut w, "205 Bye");
                return;
            }
            _ => put(&mut w, "500 Unknown command"),
        };
        if !ok {
            return;
        }
    }
}

// ---------------------------------------------------------------- API

impl TestBox {
    pub fn start(user: &str, ttypw: &str) -> TestBox {
        let state = Arc::new(Mutex::new(BoxState {
            user: user.to_string(),
            ttypw: ttypw.to_string(),
            ..Default::default()
        }));
        let stop = Arc::new(AtomicBool::new(false));
        TestBox {
            pop3: serve(&state, &stop, pop3_conn),
            smtp: serve(&state, &stop, smtp_conn),
            nntp: serve(&state, &stop, nntp_conn),
            state,
            stop,
        }
    }

    /// Persönliche Mail ablegen (Text wird als Latin-1 gesendet, falls möglich).
    pub fn add_mail(&self, bid: &str, raw: &str) {
        self.add_mail_bytes(bid, latin1_or_utf8(raw));
    }

    pub fn add_mail_bytes(&self, bid: &str, raw: Vec<u8>) {
        lock(&self.state).mails.push((bid.to_string(), raw, false));
    }

    /// Artikel anlegen; `group` entweder voller Name (`ampr.bbs.…`) oder
    /// Rubrikname der Box (`VEREINE/OEVSV`). Nummer = Reihenfolge ab 1.
    pub fn add_article(
        &self,
        group: &str,
        bid: &str,
        from: &str,
        subject: &str,
        date: &str,
        body: &str,
    ) {
        let name = full_group_name(group);
        let mut st = lock(&self.state);
        let art = Article {
            bid: bid.to_string(),
            from: from.to_string(),
            subject: subject.to_string(),
            date: date.to_string(),
            body: body.to_string(),
        };
        match st.groups.iter_mut().find(|g| g.0 == name) {
            Some(g) => g.1.push(art),
            None => st.groups.push((name, vec![art])),
        }
    }

    /// Mail in der Box löschen (wie über die Box-Seite); spätere Mails rücken
    /// in der nächsten POP3-Sitzung eine Nummer vor.
    pub fn remove_mail(&self, bid: &str) {
        lock(&self.state).mails.retain(|m| m.0 != bid);
    }

    /// Artikel in der Box löschen (Lebensdauer abgelaufen); die Nummern der
    /// späteren Artikel rücken vor wie bei OpenBCM.
    pub fn remove_article(&self, group: &str, bid: &str) {
        let name = full_group_name(group);
        if let Some(g) = lock(&self.state).groups.iter_mut().find(|g| g.0 == name) {
            g.1.retain(|a| a.bid != bid);
        }
    }

    /// BIDs der Mails im Postfach.
    pub fn mails(&self) -> Vec<String> {
        lock(&self.state)
            .mails
            .iter()
            .map(|m| m.0.clone())
            .collect()
    }

    /// Ob die Mail per RETR gelesen wurde.
    pub fn mail_read(&self, bid: &str) -> bool {
        lock(&self.state).mails.iter().any(|m| m.0 == bid && m.2)
    }

    /// Per SMTP empfangen: (Absender, Empfänger, Daten mit `\n`).
    pub fn received(&self) -> Vec<(String, String, String)> {
        lock(&self.state).received.clone()
    }

    /// Rohbytes je per SMTP angenommener Mail (Zeilenende `\n`).
    pub fn received_raw(&self) -> Vec<Vec<u8>> {
        lock(&self.state).received_raw.clone()
    }

    /// DATA-Abschnitt je angenommener Mail genau wie auf der Leitung.
    pub fn received_wire(&self) -> Vec<Vec<u8>> {
        lock(&self.state).received_wire.clone()
    }

    /// Lässt die Box `MAIL FROM` mit `500 … has to POP before SMTP.` ablehnen,
    /// als wäre die POP3-Anmeldung älter als 300 s.
    pub fn set_pop_window_expired(&self, on: bool) {
        lock(&self.state).pop_window_expired = on;
    }

    /// Empfänger, den die Box per `550` ablehnt (None = alle annehmen).
    pub fn set_reject_rcpt(&self, addr: Option<&str>) {
        lock(&self.state).reject_rcpt = addr.map(str::to_string);
    }

    /// Nimmt gesendete Mails an, beendet aber vor der Bestätigung (250) die
    /// Verbindung (Zustellung für den Absender unklar).
    pub fn set_drop_after_data(&self, on: bool) {
        lock(&self.state).drop_after_data = on;
    }

    pub fn set_locked(&self, on: bool) {
        lock(&self.state).locked = on;
    }

    /// Ob eine POP3-Anmeldung jünger als 300 s ist (POP-before-SMTP).
    pub fn pop_login_ok(&self) -> bool {
        lock(&self.state)
            .pop_login_at
            .is_some_and(|t| t.elapsed() < POP_BEFORE_SMTP)
    }
}

impl Drop for TestBox {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
