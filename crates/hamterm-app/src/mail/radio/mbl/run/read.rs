//! MBL-Abgleich: Lesen einer Nachricht (`R n`), Löschungen (`L n`, `K n`)
//! und vorgemerkte Inhalte.

use super::*;
use crate::mail::radio::mbl::{cmd_kill, cmd_list_one, cmd_read, KillResult, ReadMsg};
use crate::mail::radio::run::sevenplus_raw;
use crate::mail::sync::bare_bid;
use crate::store::mail::{MailFolder, MailMessage};

/// Höchstens so viele nicht leere Zeilen (samt Prompt) hat eine Antwort auf
/// `R n` ohne Nachricht (Fehlertext, Hinweis auf neue Mails, Prompt).
const SHORT_REPLY_LINES: usize = 4;

/// Ergebnis von `R n`.
pub(super) enum Read {
    Msg(ReadMsg),
    /// Die Box meldet die Nachricht als nicht (mehr) vorhanden bzw. nicht
    /// lesbar (Zeile der Box).
    Gone(String),
    /// Antwort ohne erkennbare Nachricht.
    Unreadable,
}

impl MblRun<'_, '_, '_> {
    /// `R n`: wartet auf Endmarke und Prompt (Mail-Text kann keinen Prompt
    /// vortäuschen) oder eine kurze Antwort mit Prompt (Nachricht fehlt).
    /// Erkannte Ergebnistexte („existiert nicht“, „nicht erlaubt“ – dieselben
    /// Wortlaute wie bei `K n`) sind ein Ergebnis; nur ein sonstiger
    /// Fehlertext der Box (nur geprüft, wenn keine Nachricht kam) beendet den
    /// Lauf.
    pub(super) fn read(&mut self, n: i64) -> Result<Read, StepErr> {
        let p = self.p;
        let c = cmd_read(n);
        self.d.send(&c)?;
        let short =
            |b: &str| b.split('\n').filter(|l| !l.trim().is_empty()).count() <= SHORT_REPLY_LINES;
        let out = self.wait_read(&|b: &str| p.read_done(b, n) || short(b))?;
        if p.read_done(&out, n) {
            return Ok(p.parse_read(&out, n).map_or(Read::Unreadable, Read::Msg));
        }
        let out = strip_prompt(&out);
        if matches!(
            p.parse_kill(out),
            Some(KillResult::NotFound | KillResult::Denied(_))
        ) {
            return Ok(Read::Gone(first_line(out)));
        }
        self.stop_on_box_error(&c, out)?;
        Ok(Read::Unreadable)
    }

    /// Wie [`Self::wait`], aber nur fertig, wenn am Prompt zusätzlich `done`
    /// zutrifft.
    fn wait_read(&mut self, done: &dyn Fn(&str) -> bool) -> Result<String, RadioError> {
        let (p, key, call) = (self.p, self.prompt.clone(), base_call(&self.box_call));
        let pred = |b: &str| at_pinned(p, &key, &call, b) && done(b);
        self.d.wait_quiet(&pred, self.t.quiet, self.t.command)
    }

    /// Vorgemerkte Löschungen. Ohne Funk-Nummer bleibt die Löschung
    /// vorgemerkt (ein Hinweis nennt die Zahl); mit Nummer wird nur gelöscht,
    /// wenn die Listenzeile darunter noch zur Mail passt. Sonst bleibt alles,
    /// wie es ist (MBL-Boxen nummerieren nicht um), der Bericht nennt die
    /// Mail.
    pub(super) fn deletes(&mut self) -> Step {
        let pend = self.store.mail_of(&self.own).pending_deletes()?;
        let mut mails = Vec::new();
        let mut unknown = 0;
        for (id, _) in pend {
            if let Some(m) = self.store.mail_get(id)? {
                if m.radio_no.is_some() {
                    mails.push(m);
                } else {
                    unknown += 1;
                }
            }
        }
        let total = mails.len();
        for (i, m) in mails.iter().enumerate() {
            self.check_abort()?;
            self.report(SyncPhase::RadioDelete, i, total, None);
            self.delete_one(m)?;
        }
        if total > 0 {
            self.report(SyncPhase::RadioDelete, total, total, None);
        }
        if unknown > 0 {
            self.rep.hints.push(format!(
                "Funk: {unknown} Löschung(en) warten – Nummer in der Box unbekannt"
            ));
        }
        Ok(())
    }

    fn delete_one(&mut self, m: &MailMessage) -> Step {
        let Some(n) = m.radio_no else {
            return Ok(());
        };
        let c = cmd_list_one(n);
        let out = self.command(&c)?;
        let list = self
            .p
            .parse_list(&out, self.now_ms)
            .map_err(|line| StepErr::Msg(format!("Liste nicht lesbar („{line}“)")))?;
        let listed: Vec<&ListEntry> = list.iter().filter(|e| e.number == n).collect();
        if listed.is_empty() {
            // Die Box hat die Nachricht nicht mehr: Löschen erledigt (wie
            // `K n` → nicht gefunden).
            self.store.mail_delete_done(m.id)?;
            return Ok(());
        }
        if !listed.iter().any(|e| delete_fits(m, e)) {
            // Unter der Nummer steht eine andere Mail: Löschen bleibt
            // vorgemerkt, die Nummer auch (MBL-Boxen nummerieren nicht um).
            self.rep.errors.push(format!(
                "Funk: Löschen von „{}“ übersprungen: Box zeigt unter Nr. {n} eine andere \
                 Nachricht",
                m.subject
            ));
            return Ok(());
        }
        let c = cmd_kill(n);
        let out = self.exchange(&c)?;
        match self.p.parse_kill(&out) {
            Some(KillResult::Killed) => {
                self.store.mail_delete_done(m.id)?;
                self.rep.deleted += 1;
            }
            Some(KillResult::NotFound) => self.store.mail_delete_done(m.id)?,
            Some(KillResult::Denied(t)) => self
                .rep
                .errors
                .push(format!("Funk: Löschen von „{}“ abgelehnt: {t}", m.subject)),
            None => {
                self.stop_on_box_error(&c, &out)?;
                return Err(StepErr::Msg(format!(
                    "Antwort auf „{c}“ nicht erkannt („{}“)",
                    first_line(&out)
                )));
            }
        }
        Ok(())
    }

    /// Vorgemerkte Inhalte (Titel ohne Text) über ihre Funk-Nummer holen.
    pub(super) fn pending(&mut self) -> Step {
        let list = self.store.mail_of(&self.own).fetch_pending()?;
        let total = list.len();
        for (i, m) in list.iter().enumerate() {
            self.check_abort()?;
            self.report(SyncPhase::RadioFetch, i, total, Some(m.id));
            match self.fetch_one(m) {
                Ok(()) => {}
                Err(e @ (StepErr::Radio(_) | StepErr::Stop)) => {
                    // Box antwortet nicht bzw. meldet einen Fehler: Vormerkung
                    // aufheben, sonst kommt dieselbe Mail in jedem Lauf wieder.
                    if matches!(e, StepErr::Stop | StepErr::Radio(RadioError::Timeout(_))) {
                        self.store.mail_set_fetch_pending(m.id, false)?;
                    }
                    return Err(e);
                }
                Err(e) => self.rep.errors.push(format!("Funk: „{}“: {e}", m.subject)),
            }
        }
        if total > 0 {
            self.report(SyncPhase::RadioFetch, total, total, None);
        }
        Ok(())
    }

    /// `R n`; passt die Mail (Absender, Tag, Betreff), Text und Kopf
    /// speichern und die Ersatzkennung durch die BID ersetzen.
    fn fetch_one(&mut self, m: &MailMessage) -> Step {
        let scope = match m.folder {
            MailFolder::Inbox => self.own.clone(),
            MailFolder::Board => m.board.clone(),
            _ => {
                self.store.mail_set_fetch_pending(m.id, false)?;
                return Ok(());
            }
        };
        let Some(n) = m.radio_no else {
            self.store.mail_set_fetch_pending(m.id, false)?;
            return Err(StepErr::Msg("keine Nummer in der Box bekannt".into()));
        };
        let read = match self.read(n)? {
            Read::Msg(r) => Some(r),
            Read::Gone(line) => {
                self.store.mail_set_fetch_pending(m.id, false)?;
                return Err(StepErr::Msg(format!(
                    "Nummer {n} nicht mehr in der Box („{line}“)"
                )));
            }
            Read::Unreadable => None,
        };
        let fits = |r: &ReadMsg| {
            call(&r.from) == call(&m.from_addr)
                && same_day(r.date_ms, m.date_ms)
                && r.subject.trim_end().starts_with(m.subject.trim_end())
        };
        let Some(r) = read.filter(|r| fits(r)) else {
            self.store.mail_set_fetch_pending(m.id, false)?;
            return Err(StepErr::Msg(format!(
                "unter Nummer {n} steht in der Box eine andere oder keine Mail mehr"
            )));
        };
        self.store
            .mail_set_article(m.id, &r.body, &r.header_lines.join("\n"))?;
        // Listentitel sind gekürzt: voller Betreff aus dem Kopf
        if !r.subject.trim().is_empty() && r.subject != m.subject {
            self.store.mail_set_subject(m.id, &r.subject)?;
        }
        if let Some(raw) = sevenplus_raw(&r.body, self.d.charset()) {
            self.store.mail_set_raw(m.id, &raw)?;
        }
        let mut id = m.id;
        let bid = bare_bid(&r.bid);
        if !bid.trim().is_empty() && is_mbl_rid(self.kind, &scope, &m.remote_id) {
            id = self.store.mail_adopt_rid(m.id, bid.trim())?;
        }
        self.store.mail_set_fetch_pending(id, false)?;
        Ok(())
    }
}

/// Passt die zu löschende Mail `m` zur Listenzeile `e`? Wie
/// [`entry_fits`]; trägt `m` eine BID (z. B. über TCP geholt, über die BID
/// zugeordnet), darf das Datum bis zu einem Tag abweichen (Datum aus POP3,
/// Zeitzone) – Absender und Betreff-Anfang müssen passen.
fn delete_fits(m: &MailMessage, e: &ListEntry) -> bool {
    if entry_fits(&m.from_addr, m.date_ms, &m.subject, e) {
        return true;
    }
    let bid = !m.remote_id.trim().is_empty() && !m.remote_id.contains('#');
    let day = |d: i64| d - d.rem_euclid(DAY_MS);
    let near = match (m.date_ms, e.date_ms) {
        (Some(a), Some(b)) => (day(a) - day(b)).abs() <= DAY_MS,
        _ => true,
    };
    bid && near
        && call(&m.from_addr) == call(&e.from)
        && m.subject.trim_end().starts_with(e.subject.trim_end())
}
