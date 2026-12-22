//! Boxtyp an der ersten Ausgabe der Box erkennen (Spec §5): SID-Zeile
//! `[BPQ-…$]` bzw. `[FBB-…$]` → MBL-Ablauf; Zahlenabfrage oder Prompt der
//! OpenBCM-Box → OpenBCM-Ablauf. Der gelesene Text geht über
//! [`ReplayLink`] unverändert an den gewählten Ablauf.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::link::{BoxLink, RadioError};
use super::mbl::fbb::guess_lang;
use super::mbl::{parse_sid, Bpq, Fbb, FbbLang, LangGuess, MblKind, Profile, Sid};
use super::openbcm::prompt_dir;
use super::run::Timing;
use crate::login::{detect as detect_login, LoginMethod};
use crate::settings::{BoxType, MailCharset};

/// So viel Text liest die Erkennung höchstens.
const MAX_READ: usize = 64 * 1024;
/// Wie oft `abort` mindestens geprüft wird.
const SLICE: Duration = Duration::from_millis(500);

pub(crate) const FOREIGN_LANG: &str =
    "FBB antwortet in einer nicht unterstützten Sprache; in der Box mit OL Englisch oder Deutsch wählen";

/// Leitung, die zuerst schon gelesenen Text liefert, dann die eigentliche.
pub(crate) struct ReplayLink<'a> {
    inner: &'a mut dyn BoxLink,
    pending: String,
}

impl<'a> ReplayLink<'a> {
    pub(crate) fn new(inner: &'a mut dyn BoxLink, pending: String) -> Self {
        ReplayLink { inner, pending }
    }
}

impl BoxLink for ReplayLink<'_> {
    fn send_line(&mut self, line: &str) -> Result<(), RadioError> {
        self.inner.send_line(line)
    }
    fn send_raw(&mut self, data: &[u8]) -> Result<(), RadioError> {
        self.inner.send_raw(data)
    }
    fn recv(&mut self, wait: Duration) -> Result<Option<String>, RadioError> {
        if !self.pending.is_empty() {
            return Ok(Some(std::mem::take(&mut self.pending)));
        }
        self.inner.recv(wait)
    }
    fn close(&mut self) {
        self.inner.close();
    }
    fn bytes(&self) -> (u64, u64) {
        self.inner.bytes()
    }
    fn charset(&self) -> MailCharset {
        self.inner.charset()
    }
    fn set_binary(&mut self, on: bool) -> Result<(), RadioError> {
        self.inner.set_binary(on)
    }
    fn transfer(&self) -> Option<crate::TransferInfo> {
        self.inner.transfer()
    }
    fn abort_transfer(&mut self) {
        self.inner.abort_transfer();
    }
    fn send_file(&mut self, path: &std::path::Path) -> Result<(), RadioError> {
        self.inner.send_file(path)
    }
}

/// Ergebnis der Erkennung.
pub(crate) enum Detected {
    OpenBcm,
    Mbl(Box<dyn Profile>, Sid),
    /// Kein Lauf; Fehlertext (ohne „Funk: “).
    Fail(String),
}

/// Was die erste Ausgabe zeigt.
enum Seen {
    Sid(Sid, String),
    OpenBcm,
}

/// Erste SID-Zeile, Zahlenabfrage (vollständige Zeile) oder OpenBCM-Prompt
/// am Ende.
fn scan(buf: &str) -> Option<Seen> {
    let segs: Vec<&str> = buf.split('\n').collect();
    let last = segs.len() - 1;
    for (i, seg) in segs.iter().enumerate() {
        if let Some(sid) = parse_sid(seg) {
            return Some(Seen::Sid(sid, seg.trim().to_string()));
        }
        if i < last && detect_login(LoginMethod::Numbers, seg).is_some() {
            return Some(Seen::OpenBcm);
        }
    }
    prompt_dir(buf).map(|_| Seen::OpenBcm)
}

/// Boxtyp zu einem SID-Namen.
enum SidKind {
    Mbl(MblKind),
    OpenBcm,
    Other,
}

fn sid_kind(sid: &Sid) -> SidKind {
    let n = sid.name.as_str();
    if n.eq_ignore_ascii_case("BPQ") {
        SidKind::Mbl(MblKind::Bpq)
    } else if n.eq_ignore_ascii_case("FBB") {
        SidKind::Mbl(MblKind::Fbb)
    } else if n.eq_ignore_ascii_case("OpenBCM") {
        SidKind::OpenBcm
    } else {
        SidKind::Other
    }
}

/// Anzeigename eines SID-Namens (`BPQ` → `BPQMail`).
fn sid_display(sid: &Sid) -> String {
    match sid_kind(sid) {
        SidKind::Mbl(MblKind::Bpq) => "BPQMail".into(),
        SidKind::Mbl(MblKind::Fbb) => "FBB".into(),
        SidKind::OpenBcm => "OpenBCM".into(),
        SidKind::Other => sid.name.clone(),
    }
}

/// Anzeigename der MBL-Box, wenn `buf` eine SID-Zeile von BPQ oder FBB
/// enthält (fest OpenBCM eingestellt, Box ist aber eine MBL-Box).
pub(crate) fn mbl_sid_name(buf: &str) -> Option<String> {
    buf.split('\n').find_map(|seg| {
        let sid = parse_sid(seg)?;
        matches!(sid_kind(&sid), SidKind::Mbl(_)).then(|| sid_display(&sid))
    })
}

fn type_name(bt: BoxType) -> &'static str {
    match bt {
        BoxType::Auto => "Automatisch",
        BoxType::OpenBcm => "OpenBCM",
        BoxType::Bpq => "BPQMail",
        BoxType::Fbb => "FBB",
    }
}

/// Erste nicht leere Zeile (für Fehlertexte).
fn first_line(text: &str) -> String {
    text.split('\n')
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("keine Antwort")
        .to_string()
}

/// Steht am Ende von `read` eine offene Frage (erster Besuch einer
/// MBL-Box)? Dann wäre jede Zeile an die Box die Antwort: nur trennen.
pub(crate) fn open_question(read: &str) -> bool {
    let last = read.split('\n').map(str::trim).rfind(|l| !l.is_empty());
    last.is_some_and(|l| l.ends_with('?') || l.ends_with(':'))
        || Bpq.question(read).is_some()
        || Fbb { lang: FbbLang::En }.question(read).is_some()
}

/// Liest weiter, bis `quiet` lang keine Daten kamen (höchstens `limit`):
/// so steht eine gerade gestellte Frage sicher im gelesenen Text.
pub(crate) fn settle(
    link: &mut dyn BoxLink,
    abort: &AtomicBool,
    read: &mut String,
    quiet: Duration,
    limit: Duration,
) -> Result<(), RadioError> {
    read_until(link, abort, read, &|_| true, limit, Some(quiet)).map(|_| ())
}

/// Liest in `buf`, bis `done` zutrifft (mit `quiet`: und danach so lange
/// Ruhe) oder `limit` um ist. `Ok(false)`: Frist um oder zu viel Text.
fn read_until(
    link: &mut dyn BoxLink,
    abort: &AtomicBool,
    buf: &mut String,
    done: &dyn Fn(&str) -> bool,
    limit: Duration,
    quiet: Option<Duration>,
) -> Result<bool, RadioError> {
    let end = Instant::now() + limit;
    let mut last_data = Instant::now();
    loop {
        if abort.load(Ordering::Relaxed) {
            return Err(RadioError::Aborted);
        }
        let is_done = done(buf);
        if is_done && quiet.is_none() {
            return Ok(true);
        }
        // Frist und Größe gelten auch während der Ruhe-Frist: eine
        // ständig sendende Gegenstelle (Bake, Knoten) hält sonst ewig hin.
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() || buf.len() > MAX_READ {
            return Ok(false);
        }
        let wait = match quiet {
            Some(q) if is_done => {
                let calm = q.saturating_sub(last_data.elapsed());
                if calm.is_zero() {
                    return Ok(true);
                }
                calm.min(left)
            }
            _ => left,
        };
        if let Some(chunk) = link.recv(wait.min(SLICE))? {
            buf.push_str(&chunk);
            last_data = Instant::now();
        }
    }
}

/// Erkennt den Boxtyp (nicht für fest OpenBCM). Alles Gelesene steht danach
/// in `read`.
pub(crate) fn detect(
    link: &mut dyn BoxLink,
    box_type: BoxType,
    abort: &AtomicBool,
    t: Timing,
    read: &mut String,
) -> Result<Detected, RadioError> {
    read_until(link, abort, read, &|b| scan(b).is_some(), t.login, None)?;
    let seen = scan(read);
    let kind = match (box_type, seen) {
        (BoxType::OpenBcm, _) => return Ok(Detected::OpenBcm),
        (BoxType::Auto, Some(Seen::OpenBcm)) => return Ok(Detected::OpenBcm),
        (BoxType::Auto, Some(Seen::Sid(sid, line))) => match sid_kind(&sid) {
            SidKind::Mbl(k) => (k, sid),
            SidKind::OpenBcm => return Ok(Detected::OpenBcm),
            SidKind::Other => {
                return Ok(Detected::Fail(format!("Boxtyp nicht erkannt: {line}")));
            }
        },
        (BoxType::Auto, None) => {
            return Ok(Detected::Fail(format!(
                "Boxtyp nicht erkannt: {}",
                first_line(read)
            )));
        }
        (fixed, seen) => {
            let want = match fixed {
                BoxType::Bpq => MblKind::Bpq,
                _ => MblKind::Fbb,
            };
            let set = type_name(fixed);
            match seen {
                Some(Seen::Sid(sid, _)) => match sid_kind(&sid) {
                    SidKind::Mbl(k) if k == want => (k, sid),
                    _ => {
                        return Ok(Detected::Fail(format!(
                            "Box meldet sich als {}, eingestellt ist {set}",
                            sid_display(&sid)
                        )));
                    }
                },
                Some(Seen::OpenBcm) => {
                    return Ok(Detected::Fail(format!(
                        "Box meldet sich als OpenBCM, eingestellt ist {set}"
                    )));
                }
                None if read.trim().is_empty() => {
                    return Ok(Detected::Fail(format!(
                        "Box antwortet nicht (eingestellt ist {set})"
                    )));
                }
                None => {
                    return Ok(Detected::Fail(format!(
                        "Box meldet sich ohne Kennung („{}“), eingestellt ist {set}",
                        first_line(read)
                    )));
                }
            }
        }
    };
    match kind {
        (MblKind::Bpq, sid) => Ok(Detected::Mbl(Box::new(Bpq), sid)),
        (MblKind::Fbb, sid) => {
            // Sprache an Begrüßung und Prompt (bzw. erster Frage) schätzen.
            // Eine Umbruch-Aufforderung (viele neue Mails bei der Anmeldung)
            // genügt auch: sie beantwortet danach der Dialog des Laufs.
            let probe = Fbb { lang: FbbLang::En };
            let ready = |b: &str| {
                probe.question(b).is_some()
                    || probe.paging(b).is_some()
                    || b.split('\n')
                        .map(str::trim)
                        .rfind(|l| !l.is_empty())
                        .is_some_and(|l| probe.is_prompt(l))
            };
            read_until(link, abort, read, &ready, t.login, Some(t.quiet))?;
            let lang = match guess_lang(read) {
                LangGuess::Foreign => return Ok(Detected::Fail(FOREIGN_LANG.into())),
                // Sprache offen, aber am Ende eine Frage, die keine der
                // bekannten Sprachen stellt (erster Besuch einer Box in
                // fremder Sprache): nicht weitermachen, jede Zeile wäre die
                // Antwort.
                LangGuess::Undecided if open_question(read) && probe.question(read).is_none() => {
                    return Ok(Detected::Fail(FOREIGN_LANG.into()));
                }
                LangGuess::De => FbbLang::De,
                LangGuess::En | LangGuess::Undecided => FbbLang::En,
            };
            Ok(Detected::Mbl(Box::new(Fbb { lang }), sid))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(buf: &str) -> &'static str {
        match scan(buf) {
            Some(Seen::Sid(s, _)) => match sid_kind(&s) {
                SidKind::Mbl(MblKind::Bpq) => "bpq",
                SidKind::Mbl(MblKind::Fbb) => "fbb",
                SidKind::OpenBcm => "openbcm-sid",
                SidKind::Other => "other",
            },
            Some(Seen::OpenBcm) => "openbcm",
            None => "-",
        }
    }

    #[test]
    fn scan_classifies_first_output() {
        assert_eq!(kind("[BPQ-6.0.24.1-IHJM$]\nHello\n"), "bpq");
        assert_eq!(
            kind("OE0NOD} Connected to BBS\n[bpq-6.0.24.1-IHJM$]\n"),
            "bpq"
        );
        assert_eq!(kind("[FBB-7.05f-AB1FHMR$]\n"), "fbb");
        assert_eq!(kind("[OpenBCM-1.13-AB1FHMRX$]\n"), "openbcm-sid");
        assert_eq!(kind("[JNOS-2.0m-B$]\n"), "other");
        assert_eq!(kind("OE0BOX>  12 11 19 10 13\n"), "openbcm");
        // Zahlenabfrage erst als ganze Zeile.
        assert_eq!(kind("OE0BOX>  12 11 19"), "-");
        assert_eq!(
            kind("OpenBCM V1.13\nHallo\nOE2WAO de OE0BOX>(OE2WAO)-->"),
            "openbcm"
        );
        assert_eq!(kind("Welcome\n"), "-");
        assert_eq!(kind(""), "-");
    }

    /// Sendet alle 100 ms eine Zeile, ohne Ende.
    struct Beacon;
    impl BoxLink for Beacon {
        fn send_line(&mut self, _: &str) -> Result<(), RadioError> {
            Ok(())
        }
        fn send_raw(&mut self, _: &[u8]) -> Result<(), RadioError> {
            Ok(())
        }
        fn recv(&mut self, wait: Duration) -> Result<Option<String>, RadioError> {
            if wait < Duration::from_millis(100) {
                std::thread::sleep(wait);
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(100));
            Ok(Some("Bake\n".into()))
        }
        fn close(&mut self) {}
        fn bytes(&self) -> (u64, u64) {
            (0, 0)
        }
        fn charset(&self) -> MailCharset {
            MailCharset::Latin1
        }
    }

    #[test]
    fn settle_is_bounded_by_limit() {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let abort = AtomicBool::new(false);
            let mut read = String::new();
            let t0 = Instant::now();
            let r = settle(
                &mut Beacon,
                &abort,
                &mut read,
                Duration::from_millis(200),
                Duration::from_millis(400),
            );
            let _ = tx.send((r, t0.elapsed()));
        });
        let (r, took) = rx
            .recv_timeout(Duration::from_secs(3))
            .expect("settle endet nicht");
        assert_eq!(r, Ok(()));
        assert!(took < Duration::from_millis(1000), "{took:?}");
    }

    #[test]
    fn replay_link_returns_pending_first() {
        struct Empty;
        impl BoxLink for Empty {
            fn send_line(&mut self, _: &str) -> Result<(), RadioError> {
                Ok(())
            }
            fn send_raw(&mut self, _: &[u8]) -> Result<(), RadioError> {
                Ok(())
            }
            fn recv(&mut self, _: Duration) -> Result<Option<String>, RadioError> {
                Ok(Some("neu".into()))
            }
            fn close(&mut self) {}
            fn bytes(&self) -> (u64, u64) {
                (3, 4)
            }
            fn charset(&self) -> MailCharset {
                MailCharset::Latin1
            }
        }
        let mut e = Empty;
        let mut r = ReplayLink::new(&mut e, "alt".into());
        assert_eq!(r.recv(Duration::ZERO).unwrap().as_deref(), Some("alt"));
        assert_eq!(r.recv(Duration::ZERO).unwrap().as_deref(), Some("neu"));
        assert_eq!(r.bytes(), (3, 4));
    }
}
