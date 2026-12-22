//! MBL-Abgleich, eine Liste für alles: `LL 1` (neueste Nummer), `L n-`,
//! Zuordnung (an mich → persönlich, an eine abonnierte Rubrik → Titel, Rest
//! verwerfen), persönliche Mails lesen, Rubrik-Titel ablegen.

use std::collections::HashMap;

use super::read::Read;
use super::*;
use crate::mail::radio::mbl::{cmd_last, cmd_list_from, ReadMsg};
use crate::mail::radio::run::sevenplus_raw;
use crate::mail::sync::bare_bid;
use crate::store::mail::{MailFolder, MailGroup, NewMail};

/// Zeile für einen Titel ohne Inhalt.
fn title_row(folder: MailFolder, board: &str, rid: String, e: &ListEntry) -> NewMail {
    let to = if e.at.is_empty() {
        e.to.clone()
    } else {
        format!("{}@{}", e.to, e.at)
    };
    NewMail {
        folder,
        board: board.to_string(),
        remote_id: rid,
        article_no: None,
        radio_no: Some(e.number),
        from_addr: e.from.clone(),
        to_addr: to,
        subject: e.subject.clone(),
        date_ms: e.date_ms,
        size: e.size,
        lines: 0,
        body: None,
        raw_headers: String::new(),
        unread: true,
        raw: None,
    }
}

impl MblRun<'_, '_, '_> {
    /// Liste der Box mit Befehl `c`; unlesbare Zeile → Schritt endet.
    fn list_of(&mut self, c: &str) -> Result<Vec<ListEntry>, StepErr> {
        let out = self.command(c)?;
        self.note_lc_filter(&out);
        self.p
            .parse_list(&out, self.now_ms)
            .map_err(|line| StepErr::Msg(format!("Liste nicht lesbar („{line}“)")))
    }

    pub(super) fn list(&mut self) -> Step {
        let hi = self.store.mail_of(&self.own).radio_high()?;
        let newest = self.list_of(&cmd_last(1))?.iter().map(|e| e.number).max();
        let Some(newest) = newest else {
            return Ok(());
        };
        let start = match hi {
            Some(h) if newest <= h => return Ok(()),
            Some(h) if newest - h <= WINDOW => h + 1,
            _ => (newest - WINDOW + 1).max(1),
        };
        if start > hi.map_or(1, |h| h + 1) {
            self.rep.radio_skipped_old = true;
        }
        let entries = self.list_of(&cmd_list_from(start))?;
        let Some(max) = entries.iter().map(|e| e.number).max() else {
            return Ok(());
        };
        let groups: Vec<MailGroup> = self
            .store
            .mail_of(&self.own)
            .groups()?
            .into_iter()
            .filter(|g| g.subscribed)
            .collect();
        let mut personal: Vec<ListEntry> = vec![];
        let mut boards: HashMap<String, Vec<ListEntry>> = HashMap::new();
        for e in entries {
            if e.kind == 'P' && base_call(&e.to) == self.own {
                personal.push(e);
            } else if e.kind == 'B' {
                if let Some(g) = groups
                    .iter()
                    .find(|g| g.name.eq_ignore_ascii_case(e.to.trim()))
                {
                    boards.entry(g.name.clone()).or_default().push(e);
                }
            }
        }
        for (g, list) in boards {
            self.store_titles(&g, list, &groups)?;
        }
        personal.sort_by_key(|e| e.number);
        let total = personal.len();
        for (i, e) in personal.iter().enumerate() {
            let res = self.check_abort().map_err(StepErr::from).and_then(|()| {
                self.report(SyncPhase::RadioPersonal, i, total, None);
                self.personal(e)
            });
            if let Err(err) = res {
                // Höchststand nur bis unter die nicht gelesene Mail: sie und
                // alles darüber kommt im nächsten Lauf wieder.
                if e.number > start {
                    self.store.mail_of(&self.own).set_radio_high(e.number - 1)?;
                }
                return Err(err);
            }
        }
        if total > 0 {
            self.report(SyncPhase::RadioPersonal, total, total, None);
        }
        self.store.mail_of(&self.own).set_radio_high(max)?;
        Ok(())
    }

    /// Höchstens N neueste Titel einer Rubrik ablegen (nur neue Nummern,
    /// nicht älter als das Höchstalter der Rubrik).
    fn store_titles(
        &mut self,
        group: &str,
        mut list: Vec<ListEntry>,
        groups: &[MailGroup],
    ) -> Step {
        list.sort_by_key(|e| std::cmp::Reverse(e.number));
        list.truncate(self.titles);
        list.reverse();
        let max_age = groups
            .iter()
            .find(|g| g.name == group)
            .map_or(30, |g| g.max_age_days);
        let cutoff = self.now_ms - i64::from(max_age) * DAY_MS;
        for e in &list {
            if e.date_ms.is_some_and(|d| d + DAY_MS <= cutoff) {
                continue;
            }
            let scope = self.store.mail_of(&self.own);
            if scope.find_radio_no(e.number)?.is_some() {
                continue;
            }
            let row = title_row(
                MailFolder::Board,
                group,
                mbl_rid(self.kind, group, e.number),
                e,
            );
            if scope.insert(&row)?.is_some() {
                self.rep.new_board += 1;
            }
        }
        Ok(())
    }

    /// Persönliche Mail `e` lesen und ablegen; nicht lesbar → Titel.
    fn personal(&mut self, e: &ListEntry) -> Step {
        if self
            .store
            .mail_of(&self.own)
            .find_radio_no(e.number)?
            .is_some()
        {
            return Ok(());
        }
        match self.read(e.number)? {
            Read::Msg(r) if entry_fits(&r.from, r.date_ms, &r.subject, e) => {
                self.store_personal(&r)
            }
            Read::Gone(line) => {
                self.rep.errors.push(format!(
                    "Funk: Mail Nr. {} „{}“ nicht lesbar: {line}",
                    e.number, e.subject
                ));
                Ok(())
            }
            _ => {
                let row = title_row(
                    MailFolder::Inbox,
                    "",
                    mbl_rid(self.kind, &self.own, e.number),
                    e,
                );
                if self.store.mail_of(&self.own).insert(&row)?.is_some() {
                    self.rep.new_personal += 1;
                }
                self.rep.errors.push(format!(
                    "Funk: Mail Nr. {} „{}“ kam beim Lesen nicht an – nur als Titel abgelegt",
                    e.number, e.subject
                ));
                Ok(())
            }
        }
    }

    /// Gelesene Mail ablegen; dieselbe BID schon da (z. B. über TCP) → nur
    /// die Funk-Nummer setzen.
    fn store_personal(&mut self, r: &ReadMsg) -> Step {
        let bid = bare_bid(&r.bid);
        let rid = if bid.trim().is_empty() {
            mbl_rid(self.kind, &self.own, r.number)
        } else {
            bid.trim().to_string()
        };
        let scope = self.store.mail_of(&self.own);
        if let Some(id) = scope.find_rid(MailFolder::Inbox, "", &rid)? {
            self.store.mail_set_radio_no(id, r.number)?;
            return Ok(());
        }
        let row = NewMail {
            folder: MailFolder::Inbox,
            board: String::new(),
            remote_id: rid,
            article_no: None,
            radio_no: Some(r.number),
            from_addr: r.from.clone(),
            to_addr: r.to.clone(),
            subject: r.subject.clone(),
            date_ms: r.date_ms,
            size: r.body.len() as i64,
            lines: r.body.lines().count() as i64,
            body: Some(r.body.clone()),
            raw_headers: r.header_lines.join("\n"),
            unread: true,
            raw: sevenplus_raw(&r.body, self.d.charset()),
        };
        if scope.insert(&row)?.is_some() {
            self.rep.new_personal += 1;
        }
        Ok(())
    }
}
