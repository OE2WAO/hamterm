//! Abgleich mit der Box (Spec 4.1): POP3 (Löschungen, neue persönliche
//! Mails), Postausgang per SMTP, Rubriken-Köpfe per NNTP. Blockierend; läuft
//! im Hintergrund-Thread des Aufrufers. Fehlertexte sind deutsch, nennen den
//! Schritt und enthalten nie das Passwort.

use std::collections::HashSet;
use std::fmt;
use std::time::{Duration, Instant};

use serde::Serialize;

use super::conn::Timeouts;
use super::nntp::{Nntp, Overview};
use super::parse::{encode_text, parse_message};
use super::pop3::Pop3;
use super::sevenplus::raw_body_of;
use super::smtp::send_mail_with;
use super::{Endpoint, MailError};
use crate::settings::{MailCharset, MailSettings, Settings};
use crate::store::mail::{MailFolder, MailGroup, MailMessage, NewMail};
use crate::store::Store;

pub(crate) const DAY_MS: i64 = 86_400_000;
/// Blockgröße für `XOVER a-b`.
const XOVER_BLOCK: i64 = 200;
/// HELO-Name gegenüber der Box.
const HELO: &str = "hamterm";
/// POP-before-SMTP gilt 300 s; mit Abstand davor frischt hamterm die
/// POP3-Anmeldung vor dem Senden auf.
const POP_REFRESH_AFTER: Duration = Duration::from_secs(240);

/// Zugangsdaten zur Box (ohne Passwort; das kommt aus dem Tresor).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MailAccount {
    pub pop3: Endpoint,
    pub smtp: Endpoint,
    pub nntp: Endpoint,
    pub user: String,
    pub home_bbs: String,
    /// Eigenes Grundrufzeichen, dessen Mail-Spiegel der Abgleich füllt.
    pub call: String,
    pub charset: MailCharset,
}

impl MailAccount {
    /// Konto des eigenen Rufzeichens `call` (SSID egal); `None`, wenn es
    /// nicht eingetragen ist oder sein TCP-Weg aus ist. Nie ein anderes
    /// Rufzeichen als Ersatz.
    pub fn from_settings(s: &Settings, call: &str) -> Option<MailAccount> {
        let entry = s.call_entry(call)?;
        MailAccount::from_mail(&entry.call, &entry.mail)
    }

    /// Konto aus den Mail-Einstellungen `m` des Rufzeichens `call`; `None`,
    /// wenn der TCP-Weg aus ist (kein Host).
    pub fn from_mail(call: &str, m: &MailSettings) -> Option<MailAccount> {
        let call = crate::own_calls::base_call(call);
        if !m.tcp_ready() || call.is_empty() {
            return None;
        }
        let host = m.host.trim();
        Some(MailAccount {
            pop3: Endpoint::new(host, m.pop3_port),
            smtp: Endpoint::new(host, m.smtp_port),
            nntp: Endpoint::new(host, m.nntp_port),
            user: m.effective_user(&call),
            home_bbs: m.effective_home_bbs(),
            charset: m.charset,
            call,
        })
    }
}

/// Weg eines Abgleichs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SyncRoute {
    #[default]
    Tcp,
    Radio,
}

/// Ergebnis eines Durchgangs (als Ereignis an die Oberfläche).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct SyncReport {
    pub new_personal: u32,
    pub new_board: u32,
    pub sent: u32,
    pub deleted: u32,
    /// Anzeigefertige Fehlertexte, je mit Schritt (`POP3: …`, `SMTP: …`,
    /// `NNTP: …`, `Funk: …`).
    pub errors: Vec<String>,
    pub finished_ms: i64,
    pub route: SyncRoute,
    /// TCP: Box nicht erreichbar (Verbindungsaufbau gescheitert).
    pub tcp_unreachable: bool,
    pub duration_ms: i64,
    /// Funk: gesendete/empfangene Bytes auf der Leitung zur Box.
    pub tx_bytes: u64,
    pub rx_bytes: u64,
    /// Funk: Mails mit Anhang, die im Postausgang auf TCP warten.
    pub held_for_tcp: u32,
    /// Funk (BPQ/FBB): Boxtyp und Version, z. B. `BPQMail 6.0.24.1`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub box_info: Option<String>,
    /// Funk (BPQ/FBB): ältere Nachrichten außerhalb des Fensters übersprungen.
    pub radio_skipped_old: bool,
    /// Funk: Boxtyp nicht erkannt oder anders als eingestellt (Lauf ohne
    /// Abgleich); die Oberfläche zeigt den Hinweis zur Fehlersuche.
    pub radio_detect_failed: bool,
    /// Funk (BPQ/FBB): anzeigefertige Hinweise, die keine Fehler sind (von
    /// der Box zurückgehaltene Mail, Rubrikenfilter im Konto).
    pub hints: Vec<String>,
}

/// Schritt eines laufenden Abgleichs (für die Fortschrittsanzeige).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncPhase {
    Pop3,
    Smtp,
    Nntp,
    /// Funk: Postausgang senden (Mails).
    RadioSend,
    /// Funk: Löschungen in der Box (Mails).
    RadioDelete,
    /// Funk: neue persönliche Mails (Mails).
    RadioPersonal,
    /// Funk: Rubriken (abonnierte Rubriken).
    RadioBoards,
    /// Funk: vorgemerkte Inhalte (Mails).
    RadioFetch,
}

/// Fortschritt: `done` von `total` Einheiten des Schritts (POP3: neue Mails,
/// SMTP: Mails im Postausgang, NNTP: abonnierte Rubriken).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct SyncProgress {
    pub phase: SyncPhase,
    pub done: u32,
    pub total: u32,
    /// Funk: Mail, deren Inhalt gerade geholt wird.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mail_id: Option<i64>,
}

/// Fehler eines Schritts: Netz/Box oder lokaler Speicher.
enum StepErr {
    Net(MailError),
    Store(String),
    /// Fertiger Hinweistext.
    Msg(String),
}

impl From<MailError> for StepErr {
    fn from(e: MailError) -> Self {
        StepErr::Net(e)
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
            StepErr::Net(e) => write!(f, "{e}"),
            StepErr::Store(e) => write!(f, "Speicherfehler: {e}"),
            StepErr::Msg(e) => write!(f, "{e}"),
        }
    }
}

/// Ist der Fehler eine reguläre Ablehnung der Box (`-ERR …` bzw. NNTP-Code)?
/// Dann ist die Verbindung weiter benutzbar. Alles andere (Abbruch,
/// Zeitüberschreitung, Größenlimit) lässt die Verbindung unbrauchbar zurück.
fn is_reply(e: &MailError) -> bool {
    match e {
        MailError::Protocol(l) => {
            l.starts_with("-ERR")
                || l.get(..3)
                    .is_some_and(|c| c.bytes().all(|b| b.is_ascii_digit()))
        }
        _ => false,
    }
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Ein ganzer Durchgang mit den Zeitlimits ab Werk.
pub fn run_sync(acc: &MailAccount, pass: &str, store: &Store, now_ms: i64) -> SyncReport {
    run_sync_with(acc, pass, store, now_ms, Timeouts::default())
}

/// Wie [`run_sync`]; meldet unterwegs den Fortschritt (nach jeder
/// gespeicherten Mail, vor jeder zu sendenden Mail und vor jeder Rubrik).
pub fn run_sync_progress(
    acc: &MailAccount,
    pass: &str,
    store: &Store,
    now_ms: i64,
    progress: &dyn Fn(SyncProgress),
) -> SyncReport {
    run_sync_full(acc, pass, store, now_ms, Timeouts::default(), progress)
}

/// Wie [`run_sync`], mit eigenen Zeitlimits (Tests).
pub fn run_sync_with(
    acc: &MailAccount,
    pass: &str,
    store: &Store,
    now_ms: i64,
    t: Timeouts,
) -> SyncReport {
    run_sync_full(acc, pass, store, now_ms, t, &|_| {})
}

fn run_sync_full(
    acc: &MailAccount,
    pass: &str,
    store: &Store,
    now_ms: i64,
    t: Timeouts,
    progress: &dyn Fn(SyncProgress),
) -> SyncReport {
    let started = Instant::now();
    let mut rep = SyncReport {
        route: SyncRoute::Tcp,
        ..SyncReport::default()
    };

    // 1.–4. POP3
    let mut login_at: Option<Instant> = None;
    if let Err(e) = pop3_pass(acc, pass, store, t, &mut rep, &mut login_at, progress) {
        rep.errors.push(format!("POP3: {e}"));
    }
    // Leere Funk-Titel, deren Mail jetzt (über POP3) da ist, zusammenführen.
    if let Err(e) = store.mail_of(&acc.call).merge_inbox_titles() {
        rep.errors.push(format!("Posteingang: Speicherfehler: {e}"));
    }

    // 5. Postausgang (nur nach POP3-Anmeldung: POP-before-SMTP); Mails mit
    // unklarer Zustellung bleiben liegen, bis der Nutzer sie erneut sendet.
    match store.mail_of(&acc.call).outbox_sendable() {
        Ok(out) if out.is_empty() => {}
        Ok(out) => match login_at {
            Some(at) => {
                if at.elapsed() >= POP_REFRESH_AFTER {
                    if let Err(e) = pop3_touch(acc, pass, t) {
                        rep.errors.push(format!("POP3: {e}"));
                    }
                }
                smtp_pass(acc, store, &out, t, &mut rep, progress);
            }
            None => rep.errors.push(
                "SMTP: Postausgang nicht gesendet – die Box verlangt vorher eine \
                 POP3-Anmeldung"
                    .to_string(),
            ),
        },
        Err(e) => rep.errors.push(format!("SMTP: Speicherfehler: {e}")),
    }

    // 6. Rubriken
    // Box über POP3 nicht erreichbar und NNTP auf demselben Host: nicht
    // noch einmal warten (der Funk-Ausweichweg soll schnell starten).
    if rep.tcp_unreachable && acc.nntp.host.eq_ignore_ascii_case(&acc.pop3.host) {
        rep.errors
            .push("NNTP: übersprungen – Box nicht erreichbar".to_string());
    } else if let Err(e) = nntp_pass(acc, store, now_ms, t, &mut rep, progress) {
        rep.errors.push(format!("NNTP: {e}"));
    }

    rep.finished_ms = self::now_ms();
    rep.duration_ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
    tracing::info!(
        new_personal = rep.new_personal,
        new_board = rep.new_board,
        sent = rep.sent,
        deleted = rep.deleted,
        errors = rep.errors.len(),
        "Mail-Abgleich beendet"
    );
    rep
}

/// Anmelden, ohne etwas zu verändern; liefert die Anzahl Mails im Postfach.
pub fn check_login(acc: &MailAccount, pass: &str) -> Result<u32, MailError> {
    let mut p = Pop3::connect(&acc.pop3)?;
    p.login(&acc.user, pass)?;
    let n = p.uidl()?.len() as u32;
    let _ = p.quit();
    Ok(n)
}

/// Kurze POP3-Anmeldung, nur um POP-before-SMTP aufzufrischen.
fn pop3_touch(acc: &MailAccount, pass: &str, t: Timeouts) -> Result<(), MailError> {
    let mut p = Pop3::connect_with(&acc.pop3, t)?;
    p.login(&acc.user, pass)?;
    let _ = p.quit();
    Ok(())
}

// ---------------------------------------------------------------- POP3

fn pop3_pass(
    acc: &MailAccount,
    pass: &str,
    store: &Store,
    t: Timeouts,
    rep: &mut SyncReport,
    login_at: &mut Option<Instant>,
    progress: &dyn Fn(SyncProgress),
) -> Result<(), StepErr> {
    // Scheitert schon der Aufbau (oder bleibt die Box bis zur Anmeldung
    // stumm), gilt sie als nicht erreichbar; eine Ablehnung nicht.
    let unreachable = |e: MailError, rep: &mut SyncReport| {
        if matches!(e, MailError::Connect(_) | MailError::Timeout) {
            rep.tcp_unreachable = true;
        }
        StepErr::Net(e)
    };
    let mut p = Pop3::connect_with(&acc.pop3, t).map_err(|e| unreachable(e, rep))?;
    p.login(&acc.user, pass).map_err(|e| unreachable(e, rep))?;
    *login_at = Some(Instant::now());
    let list = p.uidl()?;
    let mut present: HashSet<String> = list.iter().map(|(_, id)| id.clone()).collect();
    let mail = store.mail_of(&acc.call);

    // 2. Ausstehende Löschungen: DELE nur bei eindeutiger Zuordnung in dieser
    // Sitzung (die Nummern ändern sich innerhalb der Sitzung nicht).
    for (id, rid) in mail.pending_deletes()? {
        let nums: Vec<u32> = list
            .iter()
            .filter(|(_, r)| *r == rid)
            .map(|(n, _)| *n)
            .collect();
        match nums.as_slice() {
            // Über Funk nur als Titel abgelegt: die Box kennt die Ersatzkennung
            // nicht. Vorgemerkt lassen; gelöscht wird, sobald die MID bekannt
            // ist (unten beim Füllen des Titels oder in einem späteren Lauf).
            [] if is_title_rid(&rid) => {}
            [] => store.mail_delete_done(id)?,
            [n] => match p.dele(*n) {
                Ok(()) => {
                    store.mail_delete_done(id)?;
                    present.remove(&rid);
                    rep.deleted += 1;
                }
                Err(e) if is_reply(&e) => rep
                    .errors
                    .push(format!("POP3: Löschen von {rid} abgelehnt: {e}")),
                Err(e) => return Err(e.into()),
            },
            _ => rep.errors.push(format!(
                "POP3: Kennung {rid} mehrfach in der Box – nicht gelöscht"
            )),
        }
    }

    // 3. Neue Mails vollständig holen (jede sofort speichern, lokal ungelesen).
    let known = mail.known_ids(MailFolder::Inbox, "")?;
    // Über Funk nur als Titel abgelegt (Ersatzkennung `CALL#n`, ohne Text):
    // passt eine neue Mail dazu, wird der Titel gefüllt statt einer zweiten.
    let mut titles = mail.title_rows(MailFolder::Inbox, "")?;
    titles.retain(|m| is_title_rid(&m.remote_id));
    let mut used = vec![false; titles.len()];
    // Mails, die zu einem lokal gelöschten Titel passen könnten: erst nach
    // allen Abrufen entscheiden (Löschen in der Box nur bei eindeutigem Treffer).
    let mut deferred: Vec<(u32, String, NewMail, Vec<usize>)> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    let todo: Vec<&(u32, String)> = list
        .iter()
        .filter(|(_, rid)| {
            !rid.is_empty() && !known.contains(rid) && present.contains(rid) && seen.insert(rid)
        })
        .collect();
    let total = todo.len() as u32;
    if total > 0 {
        progress(SyncProgress {
            phase: SyncPhase::Pop3,
            done: 0,
            total,
            mail_id: None,
        });
    }
    for (i, (n, rid)) in todo.into_iter().enumerate() {
        let done = i as u32 + 1;
        let raw = match p.retr(*n) {
            Ok(raw) => raw,
            Err(e) if is_reply(&e) => {
                rep.errors
                    .push(format!("POP3: Mail {rid} nicht abrufbar: {e}"));
                progress(SyncProgress {
                    phase: SyncPhase::Pop3,
                    done,
                    total,
                    mail_id: None,
                });
                continue;
            }
            Err(e) => return Err(e.into()),
        };
        let m = parse_message(&raw, acc.charset);
        let lines = m.body.lines().count() as i64;
        let row = NewMail {
            folder: MailFolder::Inbox,
            board: String::new(),
            remote_id: rid.clone(),
            article_no: None,
            radio_no: None,
            from_addr: m.from,
            to_addr: m.to,
            subject: m.subject,
            date_ms: m.date_ms,
            size: raw.len() as i64,
            lines,
            body: Some(m.body),
            raw_headers: m.headers,
            unread: true,
            // 7plus: Rohbytes des Textes unverändert dazu (nie über den Zeichensatz)
            raw: raw_body_of(&raw),
        };
        let fits: Vec<usize> = (0..titles.len())
            .filter(|&k| !used[k] && title_matches(&row, &titles[k]))
            .collect();
        if fits.iter().any(|&k| titles[k].delete_pending) {
            deferred.push((*n, rid.clone(), row, fits));
        } else if let Some(&k) = fits.first() {
            used[k] = true;
            store.mail_fill_title(titles[k].id, &row)?;
        } else if mail.insert(&row)?.is_some() {
            rep.new_personal += 1;
        }
        progress(SyncProgress {
            phase: SyncPhase::Pop3,
            done,
            total,
            mail_id: None,
        });
    }

    // Lokal gelöschte Titel: nur bei eindeutigem Treffer füllen und in der
    // Box löschen (genau eine Mail passt zum Titel, sie passt nur zu diesem
    // Titel, der Titel hat eine Uhrzeit). Sonst bleibt das Löschen
    // vorgemerkt (der Funk-Weg löscht über die geprüfte Nummer) und die
    // Mail wird wie jede andere abgelegt.
    let fit_count = |k: usize, d: &[(u32, String, NewMail, Vec<usize>)]| {
        d.iter().filter(|e| e.3.contains(&k)).count()
    };
    let sure: Vec<Option<usize>> = deferred
        .iter()
        .map(|(_, _, _, fits)| match fits.as_slice() {
            [k] if titles[*k].delete_pending
                && title_has_time(&titles[*k])
                && fit_count(*k, &deferred) == 1 =>
            {
                Some(*k)
            }
            _ => None,
        })
        .collect();
    for ((n, rid, row, fits), sure) in deferred.into_iter().zip(sure) {
        if let Some(k) = sure {
            used[k] = true;
            let t = &titles[k];
            store.mail_fill_title(t.id, &row)?;
            match p.dele(n) {
                Ok(()) => {
                    store.mail_delete_done(t.id)?;
                    present.remove(&rid);
                    rep.deleted += 1;
                }
                Err(e) if is_reply(&e) => rep
                    .errors
                    .push(format!("POP3: Löschen von {rid} abgelehnt: {e}")),
                Err(e) => return Err(e.into()),
            }
        } else if let Some(&k) = fits
            .iter()
            .find(|&&k| !used[k] && !titles[k].delete_pending)
        {
            used[k] = true;
            store.mail_fill_title(titles[k].id, &row)?;
        } else if mail.insert(&row)?.is_some() {
            rep.new_personal += 1;
        }
    }

    mail.set_gone(MailFolder::Inbox, &present)?;
    // 4. QUIT
    let _ = p.quit();
    Ok(())
}

/// Ersatzkennung eines über Funk nur als Titel abgelegten Eintrags
/// (`CALL#n`, siehe [`fallback_rid`]).
fn is_title_rid(rid: &str) -> bool {
    rid.rsplit_once('#')
        .is_some_and(|(call, n)| !call.is_empty() && n.parse::<i64>().is_ok())
}

/// Hat der Titel eine Uhrzeit aus der Box-Liste (nicht der Ersatz 00:00)?
fn title_has_time(t: &MailMessage) -> bool {
    use chrono::Timelike;
    t.date_ms
        .and_then(chrono::DateTime::from_timestamp_millis)
        .is_some_and(|d| (d.hour(), d.minute()) != (0, 0))
}

/// Passt die per POP3 geholte Mail zu einem Titel aus der Box-Liste?
/// Kriterien wie [`crate::store::MailScope::find_listed`]: Absender, Tag (UTC), Zeit
/// (wenn im Titel bekannt, d. h. nicht 00:00), Betreff beginnt mit dem
/// Listentitel, Zeilenzahl ±1.
fn title_matches(mail: &NewMail, title: &MailMessage) -> bool {
    use chrono::{Datelike, Timelike};
    let Some(dt) = title
        .date_ms
        .and_then(chrono::DateTime::from_timestamp_millis)
    else {
        return false;
    };
    let dt = dt.naive_utc();
    let day = (dt.day(), dt.month(), dt.year() as u32);
    let time = Some((dt.hour(), dt.minute())).filter(|&t| t != (0, 0));
    crate::store::mail::listed_fields_match(
        &mail.from_addr,
        &mail.subject,
        mail.date_ms,
        mail.lines,
        &title.from_addr,
        day,
        time,
        &title.subject,
        u32::try_from(title.lines).unwrap_or(0),
    )
}

// ---------------------------------------------------------------- SMTP

/// Empfänger-Eingabe → SMTP-Adresse (klein): `CALL` → `call@homebbs`,
/// `CALL @ BBS` → `call@bbs`.
pub fn smtp_address(input: &str, home_bbs: &str) -> Result<String, String> {
    let invalid = || {
        format!(
            "Empfänger „{}“ ungültig – erwartet CALL oder CALL @ BOX",
            input.trim()
        )
    };
    let s = input.trim();
    let (call, bbs) = match s.split_once('@') {
        Some((c, b)) => (c.trim(), b.trim()),
        None => (s, home_bbs.trim()),
    };
    let call_ok = !call.is_empty()
        && call.len() <= 30
        && call
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !call_ok {
        return Err(invalid());
    }
    if bbs.is_empty() {
        if s.contains('@') {
            return Err(invalid());
        }
        return Err(format!(
            "Empfänger „{s}“: Heimat-Box unbekannt – bitte CALL @ BOX angeben"
        ));
    }
    let bbs_ok = bbs.len() <= 60
        && bbs
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '#' | '-' | '_'));
    if !bbs_ok {
        return Err(invalid());
    }
    Ok(format!("{call}@{bbs}").to_ascii_lowercase())
}

fn smtp_pass(
    acc: &MailAccount,
    store: &Store,
    out: &[MailMessage],
    t: Timeouts,
    rep: &mut SyncReport,
    progress: &dyn Fn(SyncProgress),
) {
    // Ohne Heimat-Box (z. B. Host als IP-Adresse) nur der Benutzer: lieber
    // als eine erfundene Box im Absender.
    let from = match acc.home_bbs.trim() {
        "" => acc.user.trim().to_ascii_lowercase(),
        bbs => format!("{}@{bbs}", acc.user.trim()).to_ascii_lowercase(),
    };
    let total = out.len() as u32;
    for (i, m) in out.iter().enumerate() {
        progress(SyncProgress {
            phase: SyncPhase::Smtp,
            done: i as u32,
            total,
            mail_id: None,
        });
        let fail = |text: String, rep: &mut SyncReport| {
            if let Err(e) = store.mail_sent_err(m.id, &text) {
                rep.errors.push(format!("SMTP: Speicherfehler: {e}"));
            }
            rep.errors.push(format!("SMTP: „{}“: {text}", m.subject));
        };
        let to = match smtp_address(&m.to_addr, &acc.home_bbs) {
            Ok(to) => to,
            Err(e) => {
                fail(e, rep);
                continue;
            }
        };
        // Verschlüsselte Mail ohne Umschlag: nie den eigenen Klartext senden.
        if m.encrypted && !m.has_raw {
            fail("Umschlag der verschlüsselten Mail fehlt".into(), rep);
            continue;
        }
        // 7plus-Teile und verschlüsselte Umschläge: Rohbytes unverändert (nie
        // `encode_text`); auf der Leitung nur CRLF und Punkt-Verdopplung.
        // `body` ist dort nur die Vorschau bzw. der eigene Klartext.
        let body = if m.has_raw {
            match store.mail_raw(m.id) {
                Ok(Some(raw)) => raw,
                Ok(None) => {
                    fail("Rohtext der Mail fehlt".into(), rep);
                    continue;
                }
                Err(e) => {
                    fail(format!("Speicherfehler: {e}"), rep);
                    continue;
                }
            }
        } else {
            encode_text(m.body.as_deref().unwrap_or(""), acc.charset)
        };
        // Verschlüsselte Mail: der echte Betreff bleibt lokal (9.11); in der
        // Box steht „Secure Message <Mail-ID>“.
        let outer;
        let subject = if m.encrypted {
            outer = super::crypt::outer_subject(&String::from_utf8_lossy(&body));
            outer.as_str()
        } else {
            m.subject.as_str()
        };
        // Mail mit Anhang: MIME-Kopfzeilen mitsenden (nur eigene, aus dem Postausgang).
        let extra = if m.has_raw || m.encrypted {
            String::new()
        } else {
            match store.mail_raw_headers(m.id) {
                Ok(h) => h.unwrap_or_default(),
                Err(e) => {
                    fail(format!("Speicherfehler: {e}"), rep);
                    continue;
                }
            }
        };
        match send_mail_with(
            &acc.smtp,
            t,
            HELO,
            &from,
            &to,
            subject,
            &body,
            acc.charset,
            &extra,
        ) {
            Ok(()) => match store.mail_sent_ok(m.id, self::now_ms()) {
                Ok(()) => rep.sent += 1,
                // gesendet, aber nicht verschoben: nächster Durchgang sendet
                // erneut – deutlich melden
                Err(e) => rep.errors.push(format!(
                    "SMTP: „{}“ gesendet, aber nicht nach Gesendet verschoben: {e}",
                    m.subject
                )),
            },
            Err(e @ MailError::Unconfirmed(_)) => {
                // Die Box hat die Mail womöglich schon: nicht automatisch
                // erneut senden (doppelte Zustellung), übrige Mails später.
                let text = e.to_string();
                if let Err(e) = store.mail_hold(m.id, &text) {
                    rep.errors.push(format!("SMTP: Speicherfehler: {e}"));
                }
                rep.errors.push(format!("SMTP: „{}“: {text}", m.subject));
                break;
            }
            Err(e) => {
                let stop = matches!(e, MailError::Connect(_) | MailError::Timeout);
                fail(e.to_string(), rep);
                if stop {
                    // Box nicht erreichbar: übrige Mails beim nächsten Abgleich.
                    break;
                }
            }
        }
    }
}

// ---------------------------------------------------------------- NNTP

/// Kennung eines Artikels: Message-ID (`BID@box`), sonst `Gruppe#Nummer`.
/// Die Ersatzkennung hängt an der Position in der Rubrik: Rücken die Nummern
/// vor, passt sie nicht mehr zum Artikel (Duplikate bzw. ein falscher Treffer
/// sind dann möglich). OpenBCM liefert im XOVER stets eine Message-ID; die
/// Ersatzkennung ist nur ein Notbehelf für Boxen ohne.
pub(crate) fn fallback_rid(group: &str, num: i64) -> String {
    format!("{group}#{num}")
}

pub(crate) fn is_fallback_rid(group: &str, rid: &str) -> bool {
    rid.strip_prefix(group)
        .and_then(|r| r.strip_prefix('#'))
        .is_some_and(|n| n.parse::<i64>().is_ok())
}

/// BID aus einer Message-ID: `<A9YOE2XZR00W@OE2XZR.#OE2.AUT.EU>` →
/// `A9YOE2XZR00W` (Klammern weg, Teil vor `@`). So stimmen die Kennungen über
/// TCP und über Funk (`BID :` im Mailkopf) überein. Ohne `@` unverändert.
pub(crate) fn bare_bid(msgid: &str) -> String {
    let s = msgid.trim();
    let s = s.strip_prefix('<').unwrap_or(s);
    let s = s.split('@').next().unwrap_or(s);
    s.strip_suffix('>').unwrap_or(s).trim().to_string()
}

fn board_rid(group: &str, o: &Overview) -> String {
    match bare_bid(&o.msgid) {
        b if b.is_empty() => fallback_rid(group, o.num),
        b => b,
    }
}

fn insert_overview(
    store: &Store,
    call: &str,
    group: &str,
    o: &Overview,
    unread: bool,
) -> Result<bool, String> {
    let row = NewMail {
        folder: MailFolder::Board,
        board: group.to_string(),
        remote_id: board_rid(group, o),
        article_no: Some(o.num),
        radio_no: None,
        from_addr: o.from.clone(),
        to_addr: String::new(),
        subject: o.subject.clone(),
        date_ms: o.date_ms,
        size: o.bytes,
        lines: o.lines,
        body: None,
        raw_headers: String::new(),
        unread,
        raw: None,
    };
    Ok(store.mail_of(call).insert(&row)?.is_some())
}

/// Rufzeichen einer Absenderangabe: ohne Klammern und `@…`, groß.
fn call_part(addr: &str) -> String {
    let a = addr.trim();
    let a = match (a.find('<'), a.rfind('>')) {
        (Some(x), Some(y)) if x < y => &a[x + 1..y],
        _ => a,
    };
    a.split('@')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase()
}

fn utc_day(ms: i64) -> Option<chrono::NaiveDate> {
    chrono::DateTime::from_timestamp_millis(ms).map(|d| d.date_naive())
}

/// Absender gleich und Betreff beginnt mit dem (evtl. gekürzten) Titel?
fn title_fits(m: &MailMessage, from: &str, subject: &str) -> bool {
    let title = m.subject.trim_end();
    call_part(&m.from_addr) == call_part(from)
        && !title.trim().is_empty()
        && subject.trim_end().starts_with(title)
}

/// Passt ein über Funk abgelegter Rubrik-Titel zum XOVER-Kopf? Absender,
/// Betreff beginnt mit dem (evtl. gekürzten) Listentitel, gleicher Tag
/// (ohne Datum auf einer Seite: kein Treffer).
fn title_fits_overview(m: &MailMessage, o: &Overview) -> bool {
    title_fits(m, &o.from, &o.subject)
        && match (m.date_ms, o.date_ms) {
            (Some(a), Some(b)) => utc_day(a) == utc_day(b),
            _ => false,
        }
}

/// Über Funk abgelegte Rubrik-Titel (Ersatzkennung `Rubrik#n`; nicht
/// gelöschte). Bringt NNTP unter derselben Nummer denselben Artikel, bekommt
/// der Titel die BID, statt dass eine zweite Zeile entsteht. Ohne passende
/// Nummer wird nicht geraten (der Titel bleibt, wie er ist).
struct RadioTitles {
    call: String,
    group: String,
    rows: Vec<MailMessage>,
}

impl RadioTitles {
    fn load(store: &Store, call: &str, group: &str) -> Result<RadioTitles, String> {
        let rows = store
            .mail_of(call)
            .fallback_rows(MailFolder::Board, group)?
            .into_iter()
            .filter(|m| is_fallback_rid(group, &m.remote_id))
            .collect();
        Ok(RadioTitles {
            call: call.to_string(),
            group: group.to_string(),
            rows,
        })
    }

    /// Titel unter der Nummer von `o` suchen und die BID übernehmen;
    /// `true`, wenn übernommen. Ist die BID schon vergeben, nie (kein
    /// Zusammenführen mit einer fremden Zeile).
    fn adopt(&mut self, store: &Store, o: &Overview) -> Result<bool, String> {
        if self.rows.is_empty() {
            return Ok(false);
        }
        let rid = board_rid(&self.group, o);
        if is_fallback_rid(&self.group, &rid) {
            return Ok(false);
        }
        let Some(k) = self
            .rows
            .iter()
            .position(|m| m.article_no == Some(o.num) && title_fits_overview(m, o))
        else {
            return Ok(false);
        };
        if store
            .mail_of(&self.call)
            .find_rid(MailFolder::Board, &self.group, &rid)?
            .is_some()
        {
            return Ok(false);
        }
        let m = self.rows.remove(k);
        store.mail_replace_rid(m.id, &rid)?;
        if o.subject.trim_end().len() > m.subject.trim_end().len() {
            store.mail_set_subject(m.id, &o.subject)?;
        }
        Ok(true)
    }
}

/// Kopf ablegen: passender Funk-Titel übernimmt die BID, sonst neue Zeile.
/// `true` nur für eine neue Zeile.
fn store_overview(
    store: &Store,
    titles: &mut RadioTitles,
    o: &Overview,
    unread: bool,
) -> Result<bool, String> {
    if titles.adopt(store, o)? {
        return Ok(false);
    }
    insert_overview(store, &titles.call, &titles.group, o, unread)
}

/// XOVER rückwärts in Blöcken ab `high` bis `low`; `visit` bekommt die
/// Artikel eines Blocks absteigend und liefert `true` zum Aufhören.
fn walk_back(
    n: &mut Nntp,
    low: i64,
    high: i64,
    charset: MailCharset,
    mut visit: impl FnMut(&[Overview]) -> Result<bool, StepErr>,
) -> Result<(), StepErr> {
    let low = low.max(1);
    let mut hi = high;
    while hi >= low {
        let lo = (hi - XOVER_BLOCK + 1).max(low);
        let mut ovs = n.xover(lo, hi, charset)?;
        ovs.sort_by_key(|a| std::cmp::Reverse(a.num));
        if visit(&ovs)? {
            break;
        }
        hi = lo - 1;
    }
    Ok(())
}

fn nntp_pass(
    acc: &MailAccount,
    store: &Store,
    now_ms: i64,
    t: Timeouts,
    rep: &mut SyncReport,
    progress: &dyn Fn(SyncProgress),
) -> Result<(), StepErr> {
    let groups: Vec<MailGroup> = store
        .mail_of(&acc.call)
        .groups()?
        .into_iter()
        .filter(|g| g.subscribed)
        .collect();
    if groups.is_empty() {
        return Ok(());
    }
    let mut n = Nntp::connect_with(&acc.nntp, t)?;
    let total = groups.len() as u32;
    for (i, g) in groups.iter().enumerate() {
        progress(SyncProgress {
            phase: SyncPhase::Nntp,
            done: i as u32,
            total,
            mail_id: None,
        });
        let r = sync_group(&mut n, store, &acc.call, g, acc.charset, now_ms)
            .and_then(|c| Ok(c + fill_gaps(&mut n, store, &acc.call, &g.name, acc.charset)?));
        match r {
            Ok(c) => rep.new_board += c,
            Err(StepErr::Net(e)) if is_reply(&e) => {
                rep.errors.push(format!("NNTP: Rubrik {}: {e}", g.name));
            }
            // Verbindung unbrauchbar oder Speicher kaputt: Schritt beenden
            Err(e) => return Err(e),
        }
    }
    let _ = n.quit();
    Ok(())
}

/// Neue Artikel-Köpfe einer abonnierten Rubrik; liefert die Anzahl.
fn sync_group(
    n: &mut Nntp,
    store: &Store,
    call: &str,
    g: &MailGroup,
    charset: MailCharset,
    now_ms: i64,
) -> Result<u32, StepErr> {
    let (_count, low, high) = n.group(&g.name)?;
    if high < 1 || high < low {
        return Ok(0);
    }
    let mail = store.mail_of(call);
    let known = mail.known_ids(MailFolder::Board, &g.name)?;
    let mut titles = RadioTitles::load(store, call, &g.name)?;
    let cutoff = now_ms - i64::from(g.max_age_days) * DAY_MS;
    let last = g.last_article;
    let mut added = 0u32;

    let fresh = last <= 0;
    // Artikelnummern sind Positionen in der Rubrik und rücken vor, wenn ältere
    // Artikel ablaufen. Prüfen, ob unter `last` noch der bekannte Artikel steht.
    // 420/423 liefert `xover` als leere Liste (Lücke, keine Umnummerierung).
    // Ein über Funk abgelegter Titel unter `last` gilt als bekannt (er
    // übernimmt dabei die BID).
    let renumbered = !fresh
        && (last > high
            || (last >= low
                && match n.xover(last, last, charset) {
                    Ok(ovs) => match ovs.first() {
                        Some(o) if !known.contains(&board_rid(&g.name, o)) => {
                            !titles.adopt(store, o)?
                        }
                        _ => false,
                    },
                    // „Kein solcher Artikel“ (430; 420/423 liefert `xover` als
                    // leere Liste): unklar → Rückwärtslauf. Andere Antworten
                    // der Box: Rubrik mit Fehler abbrechen (Lücken bleiben).
                    Err(MailError::Protocol(l)) if l.starts_with("430") => true,
                    Err(e) => return Err(e.into()),
                }));

    if renumbered {
        // Gemerkte Lücken beziehen sich auf die alten Nummern: verwerfen
        // statt auf verschobenen Nummern falsche Artikel zu holen; was
        // fehlt, bringt „Ältere laden“.
        mail.gaps_clear(&g.name)?;
        // Nach einer Umnummerierung rückwärts ab `high` bis zum ersten
        // bekannten Artikel (oder `low`); alles dazwischen ist neu – ohne
        // Altersgrenze, sonst gingen z. B. nach langer Pause Artikel verloren.
        walk_back(n, low, high, charset, |ovs| {
            for o in ovs {
                if known.contains(&board_rid(&g.name, o)) || titles.adopt(store, o)? {
                    return Ok(true);
                }
                if insert_overview(store, call, &g.name, o, true)? {
                    added += 1;
                }
            }
            Ok(false)
        })?;
    } else if fresh {
        // Erstes Holen: rückwärts ab `high` bis zum Höchstalter.
        walk_back(n, low, high, charset, |ovs| {
            let mut stop = false;
            for o in ovs {
                match o.date_ms {
                    Some(d) if d < cutoff => {
                        stop = true;
                        continue;
                    }
                    // ohne Datum: aufnehmen, wie alle neuen ungelesen
                    _ => {
                        if store_overview(store, &mut titles, o, true)? {
                            added += 1;
                        }
                    }
                }
            }
            Ok(stop)
        })?;
    } else {
        let mut a = (last + 1).max(low).max(1);
        while a <= high {
            let b = (a + XOVER_BLOCK - 1).min(high);
            for o in n.xover(a, b, charset)? {
                if store_overview(store, &mut titles, &o, true)? {
                    added += 1;
                }
            }
            a = b + 1;
        }
    }
    mail.group_set_last(&g.name, high)?;
    Ok(added)
}

/// Lücken der Rubrik (über Funk nur teilweise geholt) per `XOVER lo-hi` in
/// Blöcken schließen; Titel lokal als gelesen. Teile außerhalb dessen, was
/// die Box hat (unter `low`: abgelaufen; über `high`: holt der normale
/// Abgleich), gelten ohne Abfrage als geschlossen. Liefert die Anzahl neuer
/// Titel.
fn fill_gaps(
    n: &mut Nntp,
    store: &Store,
    call: &str,
    group: &str,
    charset: MailCharset,
) -> Result<u32, StepErr> {
    let mail = store.mail_of(call);
    let gaps = mail.gaps(group)?;
    if gaps.is_empty() {
        return Ok(0);
    }
    let (_count, low, high) = n.group(group)?;
    let mut titles = RadioTitles::load(store, call, group)?;
    let mut added = 0u32;
    for gap in gaps {
        let mut a = gap.lo.max(low).max(1);
        let hi = gap.hi.min(high);
        while a <= hi {
            let b = (a + XOVER_BLOCK - 1).min(hi);
            for o in n.xover(a, b, charset)? {
                if store_overview(store, &mut titles, &o, false)? {
                    added += 1;
                }
            }
            mail.gap_fill(group, a, b)?;
            a = b + 1;
        }
        // Rest (außerhalb der Box) ebenfalls schließen
        mail.gap_fill(group, gap.lo, gap.hi)?;
    }
    Ok(added)
}

fn nntp_err(e: StepErr) -> String {
    format!("NNTP: {e}")
}

/// Rubriken der Box (`LIST`) übernehmen; liefert alle bekannten Rubriken.
pub fn list_groups(acc: &MailAccount, store: &Store) -> Result<Vec<MailGroup>, String> {
    let mut n = Nntp::connect(&acc.nntp).map_err(|e| nntp_err(e.into()))?;
    let list = n.list().map_err(|e| nntp_err(e.into()))?;
    let _ = n.quit();
    let mail = store.mail_of(&acc.call);
    for (name, count) in &list {
        mail.group_upsert_listed(name, *count)
            .map_err(|e| nntp_err(e.into()))?;
    }
    mail.groups().map_err(|e| nntp_err(e.into()))
}

/// „Ältere laden“: Köpfe aller Artikel unterhalb des ältesten gespeicherten
/// (ohne gespeicherte: alle), lokal als gelesen. Liefert die Anzahl neuer.
pub fn load_older(acc: &MailAccount, store: &Store, group: &str) -> Result<u32, String> {
    let run = || -> Result<u32, StepErr> {
        let oldest = store.mail_of(&acc.call).board_oldest_article(group)?;
        let mut n = Nntp::connect(&acc.nntp)?;
        let (_count, low, high) = n.group(group)?;
        let upper = oldest.map_or(high, |o| (o - 1).min(high));
        let mut titles = RadioTitles::load(store, &acc.call, group)?;
        let mut added = 0u32;
        walk_back(&mut n, low, upper, acc.charset, |ovs| {
            for o in ovs {
                if store_overview(store, &mut titles, o, false)? {
                    added += 1;
                }
            }
            Ok(false)
        })?;
        let _ = n.quit();
        Ok(added)
    };
    run().map_err(nntp_err)
}

/// Text eines Rubrik-Artikels nach Bedarf holen und speichern. Hat die Mail
/// schon Text, wird sie ohne Verbindung zurückgegeben.
pub fn fetch_article(acc: &MailAccount, store: &Store, id: i64) -> Result<MailMessage, String> {
    let m = load_mail(store, id)?;
    if m.body.is_some() {
        return Ok(m);
    }
    if m.folder != MailFolder::Board {
        return Err("Diese Mail hat keinen Text".to_string());
    }
    fetch_board_article(acc, store, &m)?;
    load_mail(store, id)
}

/// Originalkopf einer Mail. Rubrik-Artikel, deren Kopf (noch) nicht
/// gespeichert ist, werden dafür erneut aus der Box geholt.
pub fn article_headers(acc: &MailAccount, store: &Store, id: i64) -> Result<String, String> {
    let stored = store
        .mail_raw_headers(id)
        .map_err(|e| format!("Speicherfehler: {e}"))?
        .ok_or_else(|| "Mail nicht gefunden".to_string())?;
    if !stored.is_empty() {
        return Ok(stored);
    }
    let m = load_mail(store, id)?;
    if m.folder != MailFolder::Board {
        return Ok(String::new());
    }
    fetch_board_article(acc, store, &m)?;
    Ok(store
        .mail_raw_headers(id)
        .map_err(|e| format!("Speicherfehler: {e}"))?
        .unwrap_or_default())
}

fn load_mail(store: &Store, id: i64) -> Result<MailMessage, String> {
    store
        .mail_get(id)
        .map_err(|e| format!("Speicherfehler: {e}"))?
        .ok_or_else(|| "Mail nicht gefunden".to_string())
}

/// Artikel per NNTP holen und Text samt Kopf (bei 7plus auch die Rohbytes)
/// speichern.
fn fetch_board_article(acc: &MailAccount, store: &Store, m: &MailMessage) -> Result<(), String> {
    // Nur mit dem Konto des Rufzeichens, dem die Mail gehört.
    if !acc.call.eq_ignore_ascii_case(&m.own_call) {
        return Err(format!(
            "Mail gehört zu Rufzeichen {}, nicht zu {}",
            m.own_call, acc.call
        ));
    }
    let Some(num) = m.article_no else {
        return Err("Diese Mail hat keinen Text".to_string());
    };
    let run = || -> Result<(), StepErr> {
        let mut n = Nntp::connect(&acc.nntp)?;
        let (_count, low, high) = n.group(&m.board)?;
        // Stimmt die Kennung unter der gespeicherten Nummer nicht (Rubrik
        // inzwischen umnummeriert), wird die neue Nummer per XOVER gesucht.
        // Die Message-ID muss übereinstimmen; fehlt sie im Artikel, gilt das
        // als Abweichung.
        let fallback = is_fallback_rid(&m.board, &m.remote_id);
        // Ersatzkennung: Artikel unter der Nummer muss zum Titel passen
        // (Absender, Betreff), sonst hat die Box neu nummeriert.
        if fallback {
            let raw = match n.article(num) {
                Ok(raw) => raw,
                Err(e) if is_reply(&e) => {
                    return Err(StepErr::Msg(
                        "Artikel ist in der Box nicht mehr vorhanden".into(),
                    ))
                }
                Err(e) => return Err(e.into()),
            };
            let _ = n.quit();
            let p = parse_message(&raw, acc.charset);
            if !title_fits(m, &p.from, &p.subject) {
                return Err(StepErr::Msg(
                    "Artikel passt nicht mehr zum Titel (Box hat neu nummeriert)".into(),
                ));
            }
            store.mail_set_article(m.id, &p.body, &p.headers)?;
            if let Some(body) = raw_body_of(&raw) {
                store.mail_set_raw(m.id, &body)?;
            }
            return Ok(());
        }
        let matches = |p: &super::parse::Parsed| {
            !p.msgid.is_empty() && bare_bid(&p.msgid).eq_ignore_ascii_case(&m.remote_id)
        };
        let mut parsed = match n.article(num) {
            Ok(raw) => Some((parse_message(&raw, acc.charset), raw)).filter(|(p, _)| matches(p)),
            Err(e) if is_reply(&e) => None,
            Err(e) => return Err(e.into()),
        };
        if parsed.is_none() {
            let mut found = None;
            walk_back(&mut n, low, high, acc.charset, |ovs| {
                found = ovs
                    .iter()
                    .find(|o| board_rid(&m.board, o).eq_ignore_ascii_case(&m.remote_id))
                    .map(|o| o.num);
                Ok(found.is_some())
            })?;
            // Per XOVER gefunden: die Nummer ist belegt; eine fehlende
            // Message-ID im Artikel wird hier hingenommen, eine abweichende nicht.
            if let Some(k) = found {
                let raw = n.article(k)?;
                parsed = Some((parse_message(&raw, acc.charset), raw))
                    .filter(|(p, _)| p.msgid.is_empty() || matches(p));
            }
        }
        let _ = n.quit();
        let (p, raw) = parsed
            .ok_or_else(|| StepErr::Msg("Artikel ist in der Box nicht mehr vorhanden".into()))?;
        store.mail_set_article(m.id, &p.body, &p.headers)?;
        // 7plus: Rohbytes des Textes unverändert dazu
        if let Some(body) = raw_body_of(&raw) {
            store.mail_set_raw(m.id, &body)?;
        }
        Ok(())
    };
    run().map_err(nntp_err)
}
