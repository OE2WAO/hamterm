//! Abgleich über Funk mit einer MBL-Box (BPQMail, FBB), Spec §7–§9, über
//! eine bereits bis zur Box stehende Leitung: Anmeldung (Fragen beim ersten
//! Besuch), Box-Kennung, Postausgang, Löschungen, eine Liste `L n-` für alles
//! (persönliche Mails lesen, Rubrik-Titel ablegen), vorgemerkte Inhalte,
//! Abmelden.
//!
//! Der Prompt der Anmeldung wird gemerkt; danach gilt eine Antwort erst als
//! vollständig, wenn ihre letzte Zeile ein Prompt der Box ist und danach Ruhe
//! herrscht. Prompts dürfen wechseln (Kanal- und Benutzerzahl, Uhrzeit,
//! Rubrik): es zählt eine Zeile, die bis auf Zahlen dem gemerkten Prompt
//! gleicht oder das Box-Rufzeichen enthält. Nach einem
//! Fehlertext der Box sendet der Lauf nur noch `B`.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use super::fbb::{lc_filter, prompt_key};
use super::{defuse_line, Bpq, Fbb, FbbLang, ListEntry, MblKind, Profile, Question, Sid, CMD_BYE};
use crate::mail::radio::link::{Dialog, Pager, RadioError};
use crate::mail::radio::run::{call, RadioOptions, RadioScope, Timing};
use crate::mail::sync::{SyncPhase, SyncProgress, SyncReport, DAY_MS};
use crate::own_calls::base_call;
use crate::store::Store;

mod list;
mod read;
mod send;

/// Fenster: so viele Nummern listet ein erster (oder lange ausgesetzter) Lauf.
pub(crate) const WINDOW: i64 = 100;
/// Höchstens so viele Fragen beim ersten Besuch.
const MAX_QUESTIONS: usize = 8;

pub(crate) const NAME_MISSING: &str = "Name unter Optionen › Station › Rufzeichen eintragen";
pub(crate) const QTH_MISSING: &str = "QTH unter Optionen › Station › Rufzeichen eintragen";
pub(crate) const UNCONFIRMED: &str = "Bestätigung der Box nicht erkannt – bitte in der Box prüfen";
pub(crate) const HELD_HINT: &str =
    "Box hält die Mail zurück (neuer Benutzer?) – der Sysop muss sie freigeben";

/// Antworten auf die Fragen beim ersten Besuch (aus Optionen → Station).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StationAnswers {
    pub name: String,
    pub qth: String,
    /// Heimat-Box (Rufzeichen ohne SSID); leer → Box-Rufzeichen.
    pub home_bbs: String,
}

/// Fehler eines Schritts.
enum StepErr {
    /// Leitungsfehler: Lauf endet.
    Radio(RadioError),
    /// Fehler ist schon im Bericht; Lauf endet mit `B`.
    Stop,
    /// Fehler ist schon im Bericht; Lauf endet ohne weitere Zeile an die
    /// Box mit Trennen der Leitung (offene Frage beim ersten Besuch: jede
    /// Zeile wäre eine Antwort und änderte das Konto).
    Hangup,
    Store(String),
    Msg(String),
}

impl From<RadioError> for StepErr {
    fn from(e: RadioError) -> Self {
        StepErr::Radio(e)
    }
}

impl From<String> for StepErr {
    fn from(e: String) -> Self {
        StepErr::Store(e)
    }
}

impl fmt::Display for StepErr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StepErr::Radio(e) => write!(f, "{e}"),
            StepErr::Stop | StepErr::Hangup => write!(f, "Lauf beendet"),
            StepErr::Store(e) => write!(f, "Speicherfehler: {e}"),
            StepErr::Msg(e) => write!(f, "{e}"),
        }
    }
}

type Step = Result<(), StepErr>;

/// Boxtyp und Version für den Bericht (`BPQMail 6.0.24.1`, `FBB 7.05f`).
fn box_info(kind: MblKind, sid: &Sid) -> String {
    let name = match kind {
        MblKind::Bpq => "BPQMail",
        MblKind::Fbb => "FBB",
    };
    if sid.version.is_empty() {
        name.to_string()
    } else {
        format!("{name} {}", sid.version)
    }
}

/// Umbruch-Erkennung je Boxtyp (FBB prüft beide Sprachen).
fn pager_of(kind: MblKind) -> Pager {
    match kind {
        MblKind::Bpq => |b| Bpq.paging(b),
        MblKind::Fbb => |b| Fbb { lang: FbbLang::En }.paging(b),
    }
}

/// Letzte nicht leere Zeile (getrimmt).
fn last_line(buf: &str) -> Option<&str> {
    buf.split('\n').map(str::trim).rfind(|l| !l.is_empty())
}

/// Text ohne die letzte nicht leere Zeile (den Prompt).
fn strip_prompt(out: &str) -> &str {
    let t = out.trim_end();
    &t[..t.rfind('\n').map_or(0, |i| i + 1)]
}

/// Vergleichsform eines Prompts: FBB ohne Kanalzahl `(n)`, jede Ziffernfolge
/// als `#`, Leerraum zusammengefasst (Benutzerzahl, Uhrzeit wechseln).
fn prompt_form(kind: MblKind, line: &str) -> String {
    let t = match kind {
        MblKind::Bpq => line.trim().to_string(),
        MblKind::Fbb => prompt_key(line),
    };
    let mut out = String::with_capacity(t.len());
    for w in t.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        let mut digit = false;
        for c in w.chars() {
            if c.is_ascii_digit() {
                if !digit {
                    out.push('#');
                }
                digit = true;
            } else {
                out.push(c);
                digit = false;
            }
        }
    }
    out
}

/// Enthält `line` das Rufzeichen `call` (ohne SSID) als eigenes Wort?
fn names_call(line: &str, call: &str) -> bool {
    !call.is_empty()
        && line
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|w| w.eq_ignore_ascii_case(call))
}

/// Ist `line` ein Prompt dieser Box? Ein Prompt der Boxart, der bis auf
/// Zahlen dem gemerkten gleicht (`key`) oder das Box-Rufzeichen nennt.
fn is_box_prompt(p: &dyn Profile, key: &str, box_call: &str, line: &str) -> bool {
    p.is_prompt(line) && (prompt_form(p.kind(), line) == key || names_call(line, box_call))
}

/// Endet der Puffer mit einem Prompt dieser Box?
fn at_pinned(p: &dyn Profile, key: &str, box_call: &str, buf: &str) -> bool {
    last_line(buf).is_some_and(|l| is_box_prompt(p, key, box_call, l))
}

/// Erste nicht leere Zeile (für Fehlertexte).
fn first_line(text: &str) -> String {
    text.split('\n')
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("keine Antwort")
        .to_string()
}

/// Gleicher Kalendertag (Monat und Tag; das Jahr raten die Zerleger je nach
/// Uhr). Unbekannt auf einer Seite: kein Widerspruch.
fn same_day(a: Option<i64>, b: Option<i64>) -> bool {
    use chrono::Datelike;
    let md = |ms: i64| {
        chrono::DateTime::from_timestamp_millis(ms - ms.rem_euclid(DAY_MS))
            .map(|d| (d.month(), d.day()))
    };
    match (a, b) {
        (Some(a), Some(b)) => md(a) == md(b),
        _ => true,
    }
}

/// Ersatzkennung eines MBL-Titels ohne BID: `GRUPPE:bpq#n` bzw.
/// `GRUPPE:fbb#n`. Eigener Namensraum neben `GRUPPE#n` der OpenBCM-Box
/// (andere Nummern); endet wie diese auf `#n`, damit der POP3-Abgleich den
/// Titel als Titel erkennt.
pub(crate) fn mbl_rid(kind: MblKind, group: &str, n: i64) -> String {
    format!("{group}:{}#{n}", kind_tag(kind))
}

/// Ist `rid` eine Ersatzkennung nach [`mbl_rid`] für `group`?
pub(crate) fn is_mbl_rid(kind: MblKind, group: &str, rid: &str) -> bool {
    rid.strip_prefix(group)
        .and_then(|r| r.strip_prefix(':'))
        .and_then(|r| r.strip_prefix(kind_tag(kind)))
        .and_then(|r| r.strip_prefix('#'))
        .is_some_and(|n| n.parse::<i64>().is_ok())
}

fn kind_tag(kind: MblKind) -> &'static str {
    match kind {
        MblKind::Bpq => "bpq",
        MblKind::Fbb => "fbb",
    }
}

/// Listenzeile `e` passt zu Absender, Tag und Betreff-Anfang.
fn entry_fits(from: &str, date_ms: Option<i64>, subject: &str, e: &ListEntry) -> bool {
    call(from) == call(&e.from)
        && same_day(date_ms, e.date_ms)
        && subject.trim_end().starts_with(e.subject.trim_end())
}

/// Ganzer MBL-Abgleich über den Dialog `d` (Leitung steht bis zur Box; die
/// Begrüßung nach der SID ist noch ungelesen). Trennt nicht; Bytezähler und
/// Dauer setzt der Aufrufer.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_mbl_sync(
    d: &mut Dialog<'_>,
    profile: &dyn Profile,
    sid: &Sid,
    store: &Store,
    opts: &RadioOptions,
    station: &StationAnswers,
    now_ms: i64,
    abort: &AtomicBool,
    progress: &dyn Fn(SyncProgress),
    sending: &dyn Fn(Option<i64>),
    t: Timing,
    rep: &mut SyncReport,
) {
    let kind = profile.kind();
    if rep.box_info.is_none() {
        rep.box_info = Some(box_info(kind, sid));
    }
    d.set_pager(pager_of(kind));
    d.set_pager_answer("");
    let mut run = MblRun {
        d,
        p: profile,
        kind,
        abort,
        store,
        own: base_call(&opts.own_call),
        box_call: opts.box_call.trim().to_ascii_uppercase(),
        station,
        titles: opts.board_titles.max(1) as usize,
        now_ms,
        t,
        rep,
        progress,
        sending,
        scope: opts.scope,
        prompt: String::new(),
        in_send: false,
        lc_noted: false,
    };
    match run.steps() {
        Ok(()) | Err(StepErr::Stop) => run.quit(),
        Err(StepErr::Hangup) => run.d.close(),
        Err(StepErr::Radio(e)) => {
            run.rep.errors.push(format!("Funk: {e}"));
            // Leitung noch da: abmelden, außer mitten im Sendedialog (dort
            // wäre `B` Titel oder Text).
            if !matches!(e, RadioError::Disconnected(_)) && !run.in_send {
                let _ = run.d.send(CMD_BYE);
            }
        }
        Err(e) => {
            run.rep.errors.push(format!("Funk: {e}"));
            run.quit();
        }
    }
    tracing::info!(
        new_personal = rep.new_personal,
        new_board = rep.new_board,
        sent = rep.sent,
        deleted = rep.deleted,
        errors = rep.errors.len(),
        "Mail-Abgleich über Funk (MBL) beendet"
    );
}

struct MblRun<'a, 'd, 'l> {
    d: &'d mut Dialog<'l>,
    p: &'a dyn Profile,
    kind: MblKind,
    abort: &'a AtomicBool,
    store: &'a Store,
    /// Eigenes Rufzeichen ohne SSID.
    own: String,
    /// Box-Rufzeichen wie eingestellt (groß).
    box_call: String,
    station: &'a StationAnswers,
    titles: usize,
    now_ms: i64,
    t: Timing,
    rep: &'a mut SyncReport,
    progress: &'a dyn Fn(SyncProgress),
    sending: &'a dyn Fn(Option<i64>),
    scope: RadioScope,
    /// Gemerkter Prompt (Vergleichsform, siehe [`prompt_form`]).
    prompt: String,
    /// Sendedialog begonnen, Endmarke noch nicht gesendet.
    in_send: bool,
    /// Hinweis auf den FBB-Rubrikenfilter schon im Bericht.
    lc_noted: bool,
}

impl MblRun<'_, '_, '_> {
    fn check_abort(&self) -> Result<(), RadioError> {
        if self.abort.load(Ordering::Relaxed) {
            Err(RadioError::Aborted)
        } else {
            Ok(())
        }
    }

    fn report(&self, phase: SyncPhase, done: usize, total: usize, mail_id: Option<i64>) {
        (self.progress)(SyncProgress {
            phase,
            done: done as u32,
            total: total as u32,
            mail_id,
        });
    }

    /// Wartet auf den gemerkten Prompt (mit Ruhe) oder auf `also`.
    fn wait(&mut self, also: &dyn Fn(&str) -> bool) -> Result<String, RadioError> {
        let (p, key, call) = (self.p, self.prompt.clone(), base_call(&self.box_call));
        let pred = |b: &str| also(b) || at_pinned(p, &key, &call, b);
        self.d.wait_quiet(&pred, self.t.quiet, self.t.command)
    }

    /// Sendet `c` und liefert die Ausgabe bis zum Prompt (ohne ihn), ohne
    /// sie auf Fehlertexte zu prüfen.
    fn exchange(&mut self, c: &str) -> Result<String, RadioError> {
        self.d.send(c)?;
        let out = self.wait(&|_| false)?;
        Ok(strip_prompt(&out).to_string())
    }

    /// Wie [`Self::exchange`]; ein Fehlertext der Box beendet den Lauf.
    fn command(&mut self, c: &str) -> Result<String, StepErr> {
        let out = self.exchange(c)?;
        self.stop_on_box_error(c, &out)?;
        Ok(out)
    }

    /// Fehlertext der Box in der Antwort auf `c`: in den Bericht, Lauf endet.
    fn stop_on_box_error(&mut self, c: &str, out: &str) -> Step {
        match self.p.box_error(out) {
            Some(line) => {
                self.rep
                    .errors
                    .push(format!("Funk: Box meldet bei „{c}“: {line}"));
                Err(StepErr::Stop)
            }
            None => Ok(()),
        }
    }

    /// FBB: Rubrikenfilter im Konto einmal als Hinweis melden.
    fn note_lc_filter(&mut self, out: &str) {
        if self.kind != MblKind::Fbb || self.lc_noted {
            return;
        }
        if let Some(lc) = lc_filter(out) {
            self.lc_noted = true;
            self.rep.hints.push(format!(
                "Funk: In der Box ist ein Rubrikenfilter (LC {lc}) gesetzt – Rubriken fehlen; \
                 in der Box mit LC * aufheben"
            ));
        }
    }

    fn steps(&mut self) -> Step {
        self.login()?;
        if let Err(e) = self.check_box() {
            self.rep
                .errors
                .push(format!("Funk: Box-Kennung: Speicherfehler: {e}"));
        }
        let names = ["Postausgang", "Löschen", "Liste", "Inhalte"];
        for (k, name) in names.into_iter().enumerate() {
            // Nur „Jetzt holen“: kein Löschen, keine Liste.
            if self.scope == RadioScope::Fetch && (k == 1 || k == 2) {
                continue;
            }
            self.check_abort()?;
            let res = match k {
                0 => self.send_outbox(),
                1 => self.deletes(),
                2 => self.list(),
                _ => self.pending(),
            };
            match res {
                Ok(()) => {}
                Err(e @ (StepErr::Radio(_) | StepErr::Stop)) => return Err(e),
                Err(e) => self.rep.errors.push(format!("Funk: {name}: {e}")),
            }
        }
        Ok(())
    }

    /// Begrüßung lesen, Fragen beim ersten Besuch beantworten, Prompt merken.
    fn login(&mut self) -> Step {
        let p = self.p;
        let mut last: Option<Question> = None;
        for _ in 0..MAX_QUESTIONS {
            let pred =
                |b: &str| p.question(b).is_some() || last_line(b).is_some_and(|l| p.is_prompt(l));
            let out = self.d.wait_quiet(&pred, self.t.quiet, self.t.login)?;
            if let Some(q) = p.question(&out) {
                // Dieselbe Frage gleich noch einmal: Antwort nicht angenommen.
                // Keine weitere Zeile (sie wäre wieder die Antwort), trennen.
                if last == Some(q) {
                    self.rep.errors.push(
                        "Funk: Box stellt dieselbe Frage erneut – Antwort nicht angenommen; \
                         bitte im Terminal in der Box prüfen"
                            .into(),
                    );
                    return Err(StepErr::Hangup);
                }
                self.answer(q)?;
                last = Some(q);
                continue;
            }
            if let Some(l) = last_line(&out).filter(|l| p.is_prompt(l)) {
                self.prompt = prompt_form(self.kind, l);
                return Ok(());
            }
        }
        self.rep
            .errors
            .push("Funk: Box fragt immer weiter – Anmeldung nicht möglich".into());
        Err(StepErr::Stop)
    }

    /// Antwort auf eine Frage beim ersten Besuch. Fehlt die Angabe, geht
    /// keine Zeile an die Box (sie wäre die Antwort): Fehler, Trennen.
    fn answer(&mut self, q: Question) -> Step {
        let missing = |run: &mut Self, text: &str| {
            run.rep.errors.push(format!("Funk: {text}"));
            Err(StepErr::Hangup)
        };
        let a = match q {
            Question::Name => match self.station.name.trim() {
                "" => return missing(self, NAME_MISSING),
                n => n.to_string(),
            },
            Question::Qth => match self.station.qth.trim() {
                "" => return missing(self, QTH_MISSING),
                q => q.to_string(),
            },
            Question::HomeBbs => {
                let h = base_call(&self.station.home_bbs);
                if h.is_empty() {
                    base_call(&self.box_call)
                } else {
                    h
                }
            }
            Question::Zip => "-".to_string(),
        };
        self.d.send(&defuse_line(self.kind, &a))?;
        Ok(())
    }

    /// Box-Kennung `typ:RUFZEICHEN`; eine andere Box → Funk-Nummern vergessen.
    fn check_box(&mut self) -> Result<(), String> {
        let kind = match self.kind {
            MblKind::Bpq => "bpq",
            MblKind::Fbb => "fbb",
        };
        let id = format!("{kind}:{}", self.box_call);
        let scope = self.store.mail_of(&self.own);
        if scope.radio_box()?.as_deref() != Some(id.as_str()) {
            scope.reset_radio()?;
            scope.set_radio_box(&id)?;
        }
        Ok(())
    }

    /// `B`; meldet sich danach ein Knoten (`reconnected to`, `Returned to
    /// Node`), dort noch einmal `B`. Trennung oder Zeitablauf sind kein Fehler.
    fn quit(&mut self) {
        let end = Instant::now() + self.t.quit;
        let left = || end.saturating_duration_since(Instant::now());
        let node = |b: &str| {
            let l = b.to_ascii_lowercase();
            l.contains("reconnected to") || l.contains("returned to node")
        };
        if self.d.send(CMD_BYE).is_err() {
            return;
        }
        if self.d.wait_for(&node, left()).is_ok() && self.d.send(CMD_BYE).is_ok() {
            let _ = self.d.wait_for(&|_| false, left());
        }
    }
}

#[cfg(test)]
mod prompt_tests {
    use super::*;

    #[test]
    fn prompt_form_ignores_numbers_and_spacing() {
        assert_eq!(
            prompt_form(MblKind::Bpq, "12 users,  de OE0BOX 14:05>"),
            prompt_form(MblKind::Bpq, "3 users, de OE0BOX 9:59>")
        );
        assert_eq!(
            prompt_form(MblKind::Fbb, "(3) OE0BOX BBS (H for help) >"),
            "OE#BOX BBS (H for help) >"
        );
        assert_ne!(
            prompt_form(MblKind::Bpq, "ALL de OE0BOX>"),
            prompt_form(MblKind::Bpq, "DX de OE0BOX>")
        );
    }

    #[test]
    fn box_prompt_by_form_or_call() {
        let key = prompt_form(MblKind::Bpq, "ALL de OE0BOX>");
        assert!(is_box_prompt(&Bpq, &key, "OE0BOX", "DX de oe0box>"));
        assert!(is_box_prompt(&Bpq, &key, "", "ALL de OE0BOX>"));
        assert!(!is_box_prompt(&Bpq, &key, "", "DX de OE0BOX>"));
        assert!(!is_box_prompt(&Bpq, &key, "OE0BOX", "DX de OE0BOXX>"));
        // Kein Prompt der Boxart (kein `>` am Ende), auch mit Rufzeichen.
        assert!(!is_box_prompt(&Bpq, &key, "OE0BOX", "Gruss an OE0BOX"));
        assert!(!is_box_prompt(
            &Bpq,
            &key,
            "OE0BOX",
            "<A>bort, <CR> Continue..>"
        ));
    }
}
