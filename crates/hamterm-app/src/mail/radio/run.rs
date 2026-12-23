//! Abgleich über Funk mit einer OpenBCM-Box (Spec §7.1, Schritte 2–8) über
//! eine bereits bis zur Box stehende Leitung: Postausgang, Löschungen, neue
//! persönliche Mails, Rubriken-Titel, gewünschte Lücken, vorgemerkte Inhalte,
//! Abmelden. Jeder Befehl wartet auf den Prompt des erwarteten Verzeichnisses
//! (eigenes Fach bzw. Rubrik), damit Mail-Text keinen Prompt vortäuschen kann.

use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::detect::{detect, mbl_sid_name, open_question, settle, Detected, ReplayLink};
use super::link::{BoxLink, Dialog, RadioError};
use super::mbl::run::run_mbl_sync;
use super::mbl::CMD_BYE;
use super::openbcm::{
    binary_mail_text, box_dir_of_group, cmd_dir, cmd_erase, cmd_quit, cmd_read, cmd_send,
    defuse_text, group_of_box_dir, is_binary_title, parse_dir, parse_dir_personal, parse_erase,
    parse_read, parse_read_single, parse_send_result, prompt_dir, strip_binary_title, text_prompt,
    title_prompt, DirEntry, DirResult, EraseOutcome, Range, ReadMail, SendOutcome,
};
use crate::mail::parse::encode_text;
use crate::mail::sevenplus::contains_sevenplus;
use crate::mail::sync::{
    fallback_rid, is_fallback_rid, smtp_address, SyncPhase, SyncProgress, SyncReport, SyncRoute,
    DAY_MS,
};
use crate::mail::MailError;
use crate::settings::{BoxType, MailCharset};
use crate::store::mail::{listed_matches, MailFolder, MailGap, MailGroup, MailMessage, NewMail};
use crate::store::Store;

mod boards;
mod inbox;
mod send;

pub use super::mbl::run::StationAnswers;
pub(crate) use send::{radio_address, raw_lines};

/// Höchstens so viele persönliche Mails je `R a-b` (bricht die Leitung ab,
/// geht nur dieser Block verloren).
const READ_BLOCK: usize = 10;
/// Blockgröße beim Holen einer ganzen Lücke.
const GAP_BLOCK: i64 = 100;
/// Längster Betreff, den die Box annimmt.
const SUBJECT_MAX: usize = 79;

/// Umfang eines Funk-Laufs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RadioScope {
    /// Alle Schritte: Postausgang, Löschen, Posteingang, Rubriken, Lücken,
    /// Inhalte.
    #[default]
    Full,
    /// Nur angeforderte Lücken und Inhalte („Jetzt holen“): keine Listen,
    /// kein Löschen; gesendet werden nur zum Senden über Funk freigegebene
    /// Mails mit Anhang.
    Fetch,
}

/// Einstellungen eines Funk-Abgleichs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RadioOptions {
    /// Eigenes Fach (Rufzeichen ohne SSID).
    pub own_call: String,
    /// Höchstens so viele (die neuesten) Titel je Rubrik und Lauf.
    pub board_titles: u32,
    /// Welche Schritte der Lauf macht.
    pub scope: RadioScope,
    /// Rufzeichen der Box (BPQ/FBB: Box-Kennung, Heimat-Box beim ersten
    /// Besuch; OpenBCM nutzt es nicht).
    pub box_call: String,
    /// Boxtyp (Optionen → Mail → Funk); `Auto` erkennt ihn an der Begrüßung.
    pub box_type: BoxType,
    /// BPQ/FBB: Antworten auf die Fragen beim ersten Besuch.
    pub station: StationAnswers,
}

/// Fristen ohne neue Daten (Tests verkürzen sie).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Timing {
    /// Bis zum ersten Prompt nach der Anmeldung.
    pub login: Duration,
    /// Je Befehl bis zum Prompt.
    pub command: Duration,
    /// Abmelden insgesamt.
    pub quit: Duration,
    /// BPQ/FBB: Ruhe nach dem Prompt, bis eine Antwort als vollständig gilt.
    pub quiet: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            login: Duration::from_secs(120),
            command: Duration::from_secs(60),
            quit: Duration::from_secs(30),
            quiet: Duration::from_millis(1500),
        }
    }
}

/// Fehler eines Schritts: Leitung (beendet den Lauf) oder Inhalt/Speicher
/// (Schritt endet, der Lauf geht weiter).
enum StepErr {
    Radio(RadioError),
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
            StepErr::Store(e) => write!(f, "Speicherfehler: {e}"),
            StepErr::Msg(e) => write!(f, "{e}"),
        }
    }
}

type Step = Result<(), StepErr>;

/// Ganzer Funk-Abgleich mit den Fristen ab Werk. Setzt voraus, dass die
/// Leitung bis zur Box steht (Anmeldung macht die Engine); trennt am Ende.
pub fn run_radio_sync(
    link: &mut dyn BoxLink,
    store: &Store,
    opts: &RadioOptions,
    now_ms: i64,
    abort: &AtomicBool,
    progress: &dyn Fn(SyncProgress),
) -> SyncReport {
    run_radio_sync_with(
        link,
        store,
        opts,
        now_ms,
        abort,
        progress,
        Timing::default(),
    )
}

/// Wie [`run_radio_sync`]; `sending` erfährt vor jeder Mail des
/// Postausgangs deren Kennung und danach `None`. Erst nach dem Aufruf liest
/// der Lauf die Mail neu (Änderungen bis dahin gehen mit, gelöschte nicht):
/// so muss die Oberfläche nur die gerade gesendete Mail sperren.
pub fn run_radio_sync_gated(
    link: &mut dyn BoxLink,
    store: &Store,
    opts: &RadioOptions,
    now_ms: i64,
    abort: &AtomicBool,
    progress: &dyn Fn(SyncProgress),
    sending: &dyn Fn(Option<i64>),
) -> SyncReport {
    run_radio_sync_hooked(
        link,
        store,
        opts,
        now_ms,
        abort,
        progress,
        sending,
        Timing::default(),
    )
}

/// Wie [`run_radio_sync`], mit eigenen Fristen (Tests).
pub(crate) fn run_radio_sync_with(
    link: &mut dyn BoxLink,
    store: &Store,
    opts: &RadioOptions,
    now_ms: i64,
    abort: &AtomicBool,
    progress: &dyn Fn(SyncProgress),
    t: Timing,
) -> SyncReport {
    run_radio_sync_hooked(link, store, opts, now_ms, abort, progress, &|_| {}, t)
}

/// Wie [`run_radio_sync_gated`], mit eigenen Fristen (Tests). Verteilt nach
/// `opts.box_type`: fest OpenBCM ohne Erkennung wie bisher; sonst erkennt
/// [`detect`] den Typ an der ersten Ausgabe der Box (Spec §5).
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_radio_sync_hooked(
    link: &mut dyn BoxLink,
    store: &Store,
    opts: &RadioOptions,
    now_ms: i64,
    abort: &AtomicBool,
    progress: &dyn Fn(SyncProgress),
    sending: &dyn Fn(Option<i64>),
    t: Timing,
) -> SyncReport {
    let started = Instant::now();
    if opts.box_type == BoxType::OpenBcm {
        return run_openbcm(
            link, store, opts, now_ms, abort, progress, sending, t, started,
        );
    }
    let mut read = String::new();
    let found = detect(link, opts.box_type, abort, t, &mut read);
    // Lauf ohne Abgleich: `B`, außer die Leitung ist weg oder die Box hat
    // gerade eine Frage des ersten Besuchs gestellt (`B` wäre die Antwort).
    // Nach Abbruch oder Trennung beim Weiterlesen geht nichts mehr an die
    // Box.
    let fail = |link: &mut dyn BoxLink,
                read: &mut String,
                e: String,
                detect_failed: bool,
                settle_first: bool| {
        let mut rep = SyncReport {
            route: SyncRoute::Radio,
            errors: vec![format!("Funk: {e}")],
            radio_detect_failed: detect_failed,
            ..SyncReport::default()
        };
        if settle_first {
            if let Err(e) = settle(link, abort, read, t.quiet, t.login) {
                rep.errors.push(format!("Funk: {e}"));
                return finish(link, rep, started);
            }
        }
        if !open_question(read) {
            bye_and_wait(link, t.quit);
        }
        finish(link, rep, started)
    };
    match found {
        Err(RadioError::Disconnected(s)) => {
            let rep = SyncReport {
                route: SyncRoute::Radio,
                errors: vec![format!("Funk: {}", RadioError::Disconnected(s))],
                ..SyncReport::default()
            };
            finish(link, rep, started)
        }
        Err(e) => fail(link, &mut read, e.to_string(), false, false),
        Ok(Detected::Fail(e)) => fail(link, &mut read, e, true, true),
        Ok(Detected::OpenBcm) => {
            let mut replay = ReplayLink::new(link, read);
            run_openbcm(
                &mut replay,
                store,
                opts,
                now_ms,
                abort,
                progress,
                sending,
                t,
                started,
            )
        }
        Ok(Detected::Mbl(_, _)) if opts.box_call.trim().is_empty() => {
            fail(link, &mut read, "Box-Rufzeichen fehlt".into(), false, true)
        }
        Ok(Detected::Mbl(profile, sid)) => {
            let mut replay = ReplayLink::new(link, read);
            let mut rep = SyncReport {
                route: SyncRoute::Radio,
                ..SyncReport::default()
            };
            {
                let mut d = Dialog::new(&mut replay, abort);
                run_mbl_sync(
                    &mut d,
                    &*profile,
                    &sid,
                    store,
                    opts,
                    &opts.station,
                    now_ms,
                    abort,
                    progress,
                    sending,
                    t,
                    &mut rep,
                );
            }
            finish(&mut replay, rep, started)
        }
    }
}

/// `B` senden und kurz auf das Trennen warten (Lauf ohne Abgleich).
fn bye_and_wait(link: &mut dyn BoxLink, wait: Duration) {
    if link.send_line(CMD_BYE).is_err() {
        return;
    }
    let end = Instant::now() + wait;
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        if link.recv(left.min(Duration::from_millis(500))).is_err() {
            return;
        }
    }
}

/// Ende eines Laufs: Leitung trennen, Bytezähler, Dauer, Zeitpunkt.
fn finish(link: &mut dyn BoxLink, mut rep: SyncReport, started: Instant) -> SyncReport {
    link.close();
    let (tx, rx) = link.bytes();
    rep.tx_bytes = tx;
    rep.rx_bytes = rx;
    rep.duration_ms = started.elapsed().as_millis() as i64;
    rep.finished_ms = chrono::Utc::now().timestamp_millis();
    tracing::info!(
        new_personal = rep.new_personal,
        new_board = rep.new_board,
        sent = rep.sent,
        deleted = rep.deleted,
        errors = rep.errors.len(),
        tx = rep.tx_bytes,
        rx = rep.rx_bytes,
        "Mail-Abgleich über Funk beendet"
    );
    rep
}

/// Abgleich mit einer OpenBCM-Box (bisheriger Ablauf).
#[allow(clippy::too_many_arguments)]
fn run_openbcm(
    link: &mut dyn BoxLink,
    store: &Store,
    opts: &RadioOptions,
    now_ms: i64,
    abort: &AtomicBool,
    progress: &dyn Fn(SyncProgress),
    sending: &dyn Fn(Option<i64>),
    t: Timing,
    started: Instant,
) -> SyncReport {
    let mut rep = SyncReport {
        route: SyncRoute::Radio,
        ..SyncReport::default()
    };
    let charset = link.charset();
    {
        let mut run = Run {
            d: Dialog::new(link, abort),
            abort,
            store,
            own: opts.own_call.trim().to_ascii_uppercase(),
            titles: i64::from(opts.board_titles.max(1)),
            now_ms,
            t,
            charset,
            rep: &mut rep,
            progress,
            sending,
            dirs: HashMap::new(),
            in_send: false,
            scope: opts.scope,
            wrong_box: false,
        };
        match run.steps() {
            // Falsche Box: nur trennen.
            Ok(()) if run.wrong_box => {}
            Ok(()) => run.quit(),
            Err(e) => {
                run.rep.errors.push(format!("Funk: {e}"));
                // Leitung noch da: abmelden, außer mitten im Sendedialog
                // (dort wäre `Q` Betreff oder Text; Trennen verwirft die Mail).
                if !matches!(e, RadioError::Disconnected(_)) && !run.in_send {
                    let _ = run.d.send(cmd_quit());
                }
            }
        }
    }
    finish(link, rep, started)
}

/// Betreff für die Box: Steuerzeichen raus (Tab → Leerzeichen), führendes
/// `<@$|#` durch ein vorangestelltes Leerzeichen entschärft, höchstens 79
/// Zeichen.
pub fn radio_subject(s: &str) -> String {
    let mut t: String = s
        .chars()
        .filter_map(|c| match c {
            '\t' => Some(' '),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect();
    if t.starts_with(['<', '@', '$', '|', '#']) {
        t.insert(0, ' ');
    }
    t.chars().take(SUBJECT_MAX).collect()
}

/// Zeitpunkt (UTC, ms) einer Listenzeile; ohne Uhrzeit 00:00.
fn entry_ms(e: &DirEntry) -> i64 {
    let (d, m, y) = e.date;
    let (hh, mm) = e.time.unwrap_or((0, 0));
    chrono::NaiveDate::from_ymd_opt(y as i32, m, d)
        .and_then(|day| day.and_hms_opt(hh, mm, 0))
        .map_or(0, |dt| dt.and_utc().timestamp_millis())
}

/// Rohbytes eines gelesenen 7plus-Textes (wie im TCP-Weg nur bei 7plus).
pub(crate) fn sevenplus_raw(body: &str, cs: MailCharset) -> Option<Vec<u8>> {
    let bytes = encode_text(&format!("{body}\n"), cs);
    contains_sevenplus(&bytes).then_some(bytes)
}

/// Rufzeichen einer Adresse (ohne `@…`, Anzeigenamen, Klammern), groß.
pub(crate) fn call(addr: &str) -> String {
    let a = addr.trim().trim_start_matches('<');
    a.split(['@', ' ', '>'])
        .next()
        .unwrap_or("")
        .to_ascii_uppercase()
}

/// Letzter Teil eines Box-Verzeichnisses (`VEREINE/OEVSV` → `OEVSV`).
fn last_part(dir: &str) -> &str {
    dir.rsplit('/').next().unwrap_or(dir)
}

struct Run<'a, 'b> {
    d: Dialog<'b>,
    abort: &'a AtomicBool,
    store: &'a Store,
    own: String,
    titles: i64,
    now_ms: i64,
    t: Timing,
    charset: MailCharset,
    rep: &'a mut SyncReport,
    progress: &'a dyn Fn(SyncProgress),
    /// Kennung der Mail, die gerade gesendet wird (siehe [`run_radio_sync_gated`]).
    sending: &'a dyn Fn(Option<i64>),
    /// Gruppenname → Verzeichnis der Box (aus dem Prompt).
    dirs: HashMap<String, String>,
    /// Sendedialog begonnen, Endmarke noch nicht gesendet.
    in_send: bool,
    scope: RadioScope,
    /// Statt OpenBCM meldet sich eine MBL-Box: nichts mehr senden.
    wrong_box: bool,
}

impl Run<'_, '_> {
    fn check_abort(&self) -> Result<(), RadioError> {
        if self.abort.load(Ordering::Relaxed) {
            Err(RadioError::Aborted)
        } else {
            Ok(())
        }
    }

    fn report(&self, phase: SyncPhase, done: usize, total: usize) {
        self.report_mail(phase, done, total, None);
    }

    /// Fortschritt mit der Mail, die gerade bearbeitet wird.
    fn report_mail(&self, phase: SyncPhase, done: usize, total: usize, mail_id: Option<i64>) {
        (self.progress)(SyncProgress {
            phase,
            done: done as u32,
            total: total as u32,
            mail_id,
        });
    }

    /// Befehl senden, auf den Prompt von `expect` warten.
    fn cmd(&mut self, c: &str, expect: Option<&str>) -> Result<(String, String), RadioError> {
        self.d.send(c)?;
        self.d.wait_prompt_in(self.t.command, expect)
    }

    /// Befehl im eigenen Fach.
    fn cmd_own(&mut self, c: &str) -> Result<String, RadioError> {
        let own = self.own.clone();
        Ok(self.cmd(c, Some(&own))?.0)
    }

    /// Steht unter Nummer `n` im Verzeichnis `dir` noch die gespeicherte Mail
    /// mit dieser Nummer? (`D <dir> <n>`, Vergleich: [`still_listed`]).
    /// Ohne gespeicherte Zeile
    /// unter `n` lässt sich nichts prüfen: `true`.
    fn number_holds(
        &mut self,
        folder: MailFolder,
        board: &str,
        dir: &str,
        n: i64,
    ) -> Result<bool, StepErr> {
        let Some(id) = self
            .store
            .mail_of(&self.own)
            .find_article(folder, board, n)?
        else {
            return Ok(true);
        };
        let Some(m) = self.store.mail_get(id)? else {
            return Ok(true);
        };
        let out = self.cmd(&cmd_dir(dir, Range::One(n)), Some(dir))?.0;
        // Eigenes Fach: „keine Nachricht“ in jeder Sprache der Box.
        let res = if folder == MailFolder::Inbox {
            parse_dir_personal(&out)
        } else {
            parse_dir(&out)
        };
        match res {
            DirResult::Entries { entries, .. } => {
                Ok(entries.iter().any(|e| e.number == n && still_listed(&m, e)))
            }
            DirResult::Empty => Ok(false),
            DirResult::Unknown => Err(StepErr::Msg(format!(
                "Liste {dir} nicht lesbar ({})",
                first_line(&out)
            ))),
        }
    }

    /// Die Box hat umnummeriert (Reorganisation, abgelaufene Rubrikbeiträge):
    /// Listenzeilen den gespeicherten Mails zuordnen und alle Nummern des
    /// Ordners/der Rubrik neu setzen (nicht zugeordnete vergessen).
    fn renumber(
        &mut self,
        folder: MailFolder,
        board: &str,
        scope: &str,
        entries: &[DirEntry],
    ) -> Result<(), StepErr> {
        let mut map = Vec::new();
        let mut used = std::collections::HashSet::new();
        for e in entries {
            let hit = self
                .store
                .mail_of(&self.own)
                .find_listed(folder, board, &e.from, e.date, e.time, &e.subject, e.lines)?;
            if let Some(id) = hit {
                if used.insert(id) {
                    map.push((id, e.number));
                }
            }
        }
        tracing::info!(
            board,
            mapped = map.len(),
            listed = entries.len(),
            "Funk: Box hat umnummeriert, Nummern neu zugeordnet"
        );
        self.store
            .mail_of(&self.own)
            .renumber(folder, board, scope, &map)?;
        Ok(())
    }

    /// Alle Schritte; `Err` nur bei Leitungsfehlern (Lauf endet).
    fn steps(&mut self) -> Result<(), RadioError> {
        // Leere Titel, deren Mail es schon gibt (POP3), vorher bereinigen:
        // sonst holt `R` sie noch einmal über Funk.
        if let Err(e) = self.store.mail_of(&self.own).merge_inbox_titles() {
            self.rep
                .errors
                .push(format!("Funk: Posteingang: Speicherfehler: {e}"));
        }
        let own = self.own.clone();
        // Meldet sich statt OpenBCM eine BPQ-/FBB-Box (SID-Zeile), nichts
        // senden: `Q` wäre bei einem ersten Besuch die Antwort auf die Frage
        // nach dem Namen.
        let stop = |b: &str| mbl_sid_name(b).is_some();
        if let Err(text) = self.d.wait_prompt_or(self.t.login, Some(&own), &stop)? {
            let name = mbl_sid_name(&text).unwrap_or_default();
            self.rep.errors.push(format!(
                "Funk: Box meldet sich als {name}, eingestellt ist OpenBCM"
            ));
            self.rep.radio_detect_failed = true;
            self.wrong_box = true;
            return Ok(());
        }
        let names = [
            "Postausgang",
            "Löschen",
            "Posteingang",
            "Rubriken",
            "Lücken",
            "Inhalte",
        ];
        for (k, name) in names.into_iter().enumerate() {
            // Nur „Jetzt holen“: kein Löschen, keine Listen; der Postausgang
            // sendet nur freigegebene Mails mit Anhang.
            if self.scope == RadioScope::Fetch && (1..4).contains(&k) {
                continue;
            }
            self.check_abort()?;
            let res = match k {
                0 => self.send_outbox(),
                1 => self.deletes(),
                2 => self.personal(),
                3 => self.boards(),
                4 => self.gaps(),
                _ => self.pending(),
            };
            // Neue Titel aus der Liste, deren Mail schon da ist: gleich bereinigen.
            if k == 2 {
                if let Err(e) = self.store.mail_of(&self.own).merge_inbox_titles() {
                    self.rep
                        .errors
                        .push(format!("Funk: Posteingang: Speicherfehler: {e}"));
                }
            }
            match res {
                Ok(()) => {}
                Err(StepErr::Radio(e)) => return Err(e),
                Err(e) => self.rep.errors.push(format!("Funk: {name}: {e}")),
            }
        }
        Ok(())
    }

    /// `Q`; hinter einem Knoten (`reconnected to`, Prompt `=>`) dort noch
    /// einmal `Q`. Trennung oder Zeitablauf sind kein Fehler.
    fn quit(&mut self) {
        let end = Instant::now() + self.t.quit;
        let left = || end.saturating_duration_since(Instant::now());
        let node = |b: &str| b.contains("reconnected to") && b.trim_end().ends_with("=>");
        if self.d.send(cmd_quit()).is_err() {
            return;
        }
        let done = |b: &str| b.contains("73!") || node(b);
        if let Ok(text) = self.d.wait_for(&done, left()) {
            if node(&text) && self.d.send(cmd_quit()).is_ok() {
                let _ = self.d.wait_for(&|b: &str| b.contains("73!"), left());
            }
        }
    }
}

/// Steht `m` noch unter der Listenzeile `e`? Mit Uhrzeit (eigenes Fach):
/// Absender und Zeitpunkt auf die Minute – der Betreff kann lokal anders
/// lauten (dieselbe MID schon über POP3, Nummer beim Lesen übernommen).
/// Ohne Uhrzeit (Rubriken): Absender, Tag und Betreff-Anfang; die Zeilenzahl
/// nicht, sie ändert sich mit dem geholten Text.
fn still_listed(m: &MailMessage, e: &DirEntry) -> bool {
    let unit = if e.time.is_some() { 60_000 } else { DAY_MS };
    let same = call(&m.from_addr) == call(&e.from)
        && m.date_ms.map(|d| d - d.rem_euclid(unit)) == Some(entry_ms(e));
    same && (e.time.is_some() || m.subject.trim_end().starts_with(e.subject.trim_end()))
}

/// Passt eine gelesene Mail zur angeforderten Listenzeile? Absender,
/// Zeitpunkt (mit Uhrzeit auf die Minute, sonst der Tag), Betreff beginnt
/// mit dem (evtl. gekürzten) Listentitel, Zeilen ±1. Schützt davor, dass
/// eine Trennlinie mit Kopfzeile im Mail-Text als eigene Mail abgelegt wird.
fn read_fits(r: &ReadMail, e: &DirEntry) -> bool {
    let unit = if e.time.is_some() { 60_000 } else { DAY_MS };
    call(&r.from) == call(&e.from)
        && r.date_ms.map(|d| d - d.rem_euclid(unit)) == Some(entry_ms(e))
        && r.subject.trim_end().starts_with(e.subject.trim_end())
        && (i64::from(r.lines) - i64::from(e.lines)).abs() <= 1
}

/// Passt eine gelesene Mail zu einem gespeicherten Titel? Absender, Tag
/// (falls bekannt), Betreff beginnt mit dem gespeicherten.
fn read_fits_message(r: &ReadMail, m: &MailMessage) -> bool {
    let day = |d: i64| d - d.rem_euclid(DAY_MS);
    call(&r.from) == call(&m.from_addr)
        && m.date_ms
            .is_none_or(|md| r.date_ms.map(day) == Some(day(md)))
        && strip_binary_title(&r.subject)
            .trim_end()
            .starts_with(strip_binary_title(&m.subject).trim_end())
}

/// Erste nicht leere Zeile ohne Prompt (für Fehlertexte).
fn first_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && prompt_dir(l).is_none())
        .unwrap_or("keine Antwort")
        .to_string()
}

/// Zeile für einen Titel ohne Inhalt aus einer Listenzeile.
fn title_row(folder: MailFolder, board: &str, rid: String, e: &DirEntry, unread: bool) -> NewMail {
    NewMail {
        folder,
        board: board.to_string(),
        remote_id: rid,
        article_no: Some(e.number),
        radio_no: None,
        from_addr: e.from.clone(),
        to_addr: e.to.clone().unwrap_or_default(),
        subject: e.subject.clone(),
        date_ms: Some(entry_ms(e)),
        size: 0,
        lines: i64::from(e.lines),
        body: None,
        raw_headers: String::new(),
        unread,
        raw: None,
    }
}
