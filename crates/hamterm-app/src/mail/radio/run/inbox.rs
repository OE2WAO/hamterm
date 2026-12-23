//! Funk-Abgleich, eigenes Fach: Löschungen und neue persönliche Mails.

use super::*;

/// Was mit einer Listenzeile geschieht (in Nummernfolge ausgeführt).
enum Act {
    Known(i64, i64),
    /// Nur als Titel ablegen (ungelesen?).
    Title(DirEntry, bool),
    Read(Vec<DirEntry>),
}

impl Run<'_, '_> {
    /// Vorgemerkte Löschungen. Gelöscht wird nur, wenn die Listenzeile unter
    /// der Nummer noch zur Mail passt; sonst wird die Nummer vergessen.
    pub(super) fn deletes(&mut self) -> Step {
        let pend = self.store.mail_of(&self.own).pending_deletes()?;
        if pend.is_empty() {
            return Ok(());
        }
        let mut mails = Vec::new();
        for (id, _) in pend {
            if let Some(m) = self.store.mail_get(id)? {
                mails.push(m);
            }
        }
        let own = self.own.clone();
        // Ohne Nummer: einmal das ganze Fach listen und zuordnen.
        if mails.iter().any(|m| m.article_no.is_none()) {
            let out = self.cmd_own(&format!("D {own}"))?;
            if let DirResult::Entries { entries, .. } = parse_dir_personal(&out) {
                for e in &entries {
                    if let Some(m) = mails.iter_mut().find(|m| {
                        m.article_no.is_none()
                            && listed_matches(m, &e.from, e.date, e.time, &e.subject, e.lines)
                    }) {
                        self.store.mail_set_article_no(m.id, e.number)?;
                        m.article_no = Some(e.number);
                    }
                }
            }
        }
        let total = mails.len();
        for (i, m) in mails.iter().enumerate() {
            self.check_abort()?;
            self.report(SyncPhase::RadioDelete, i, total);
            let Some(n) = m.article_no else {
                continue; // bleibt vorgemerkt
            };
            let out = self.cmd_own(&cmd_dir(&own, Range::One(n)))?;
            let fits = match parse_dir_personal(&out) {
                DirResult::Entries { entries, .. } => entries.iter().any(|e| {
                    e.number == n && listed_matches(m, &e.from, e.date, e.time, &e.subject, e.lines)
                }),
                _ => false,
            };
            if !fits {
                // Nummer veraltet: neu zuordnen in einem späteren Durchgang
                self.store.mail_clear_article_no(m.id)?;
                continue;
            }
            let out = self.cmd_own(&cmd_erase(&own, n))?;
            match parse_erase(&out) {
                EraseOutcome::Erased => {
                    self.store.mail_delete_done(m.id)?;
                    self.rep.deleted += 1;
                }
                EraseOutcome::NotFound => self.store.mail_delete_done(m.id)?,
                EraseOutcome::Denied(t) => self
                    .rep
                    .errors
                    .push(format!("Funk: Löschen von „{}“ abgelehnt: {t}", m.subject)),
            }
        }
        if total > 0 {
            self.report(SyncPhase::RadioDelete, total, total);
        }
        Ok(())
    }

    /// Neue persönliche Mails ab der höchsten bekannten Nummer. Erster Lauf
    /// (keine Nummer bekannt): die letzten N; gelesene davon nur als Titel.
    pub(super) fn personal(&mut self) -> Step {
        let mut max = self
            .store
            .mail_of(&self.own)
            .max_article(MailFolder::Inbox, "")?;
        let own = self.own.clone();
        // Nummern gelten nur bis zur nächsten Reorganisation der Box (auch
        // nach eigenem `E`): steht unter der höchsten bekannten Nummer nicht
        // mehr dieselbe Mail, die letzten N listen und neu zuordnen.
        if let Some(m) = max {
            if !self.number_holds(MailFolder::Inbox, "", &own, m)? {
                let out = self.cmd_own(&cmd_dir(&own, Range::Last(self.titles as u32)))?;
                let entries = match parse_dir_personal(&out) {
                    DirResult::Entries { entries, .. } => entries,
                    DirResult::Empty => vec![],
                    DirResult::Unknown => {
                        return Err(StepErr::Msg(format!(
                            "Liste des Fachs {own} nicht lesbar ({})",
                            first_line(&out)
                        )))
                    }
                };
                self.renumber(MailFolder::Inbox, "", &own, &entries)?;
                max = self
                    .store
                    .mail_of(&self.own)
                    .max_article(MailFolder::Inbox, "")?;
            }
        }
        let range = match max {
            Some(m) => Range::From(m + 1),
            None => Range::Last(self.titles as u32),
        };
        let out = self.cmd_own(&cmd_dir(&own, range))?;
        let entries = match parse_dir_personal(&out) {
            DirResult::Entries { entries, .. } => entries,
            DirResult::Empty => return Ok(()),
            DirResult::Unknown => {
                return Err(StepErr::Msg(format!(
                    "Liste des Fachs {own} nicht lesbar ({})",
                    first_line(&out)
                )))
            }
        };
        // Erst nur einordnen (nichts speichern), aufsteigend nach Nummer.
        let mut entries: Vec<DirEntry> = entries
            .into_iter()
            .filter(|e| max.is_none_or(|m| e.number > m))
            .collect();
        entries.sort_by_key(|e| e.number);
        let mut acts: Vec<Act> = vec![];
        for e in entries {
            let hit = self.store.mail_of(&self.own).find_listed(
                MailFolder::Inbox,
                "",
                &e.from,
                e.date,
                e.time,
                &e.subject,
                e.lines,
            )?;
            let act = match hit {
                // schon da (z. B. über POP3): nur die Nummer, keine Funkzeit
                Some(id) => Act::Known(id, e.number),
                // erster Lauf: gelesene nur als Titel (Inhalt auf Klick)
                None if max.is_none() && matches!(e.mark, 'R' | 'r') => Act::Title(e, false),
                // Binärmail: `R` startet DIDADIT statt Text – nur der Titel
                None if is_binary_title(&e.subject) => {
                    let unread = !matches!(e.mark, 'R' | 'r');
                    Act::Title(e, unread)
                }
                None => match acts.last_mut() {
                    Some(Act::Read(b)) if b.len() < READ_BLOCK => {
                        b.push(e);
                        continue;
                    }
                    _ => Act::Read(vec![e]),
                },
            };
            acts.push(act);
        }
        // Der Reihe nach ausführen: eine Nummer (und damit „höchste bekannte
        // Nummer“) wird erst gespeichert, wenn alle kleineren Mails gelesen
        // sind. Bricht ein Lesen ab, bleibt alles darüber für den nächsten Lauf.
        let total: usize = acts
            .iter()
            .map(|a| match a {
                Act::Read(b) => b.len(),
                _ => 0,
            })
            .sum();
        let mut done = 0;
        for act in acts {
            match act {
                Act::Known(id, n) => self.store.mail_set_article_no(id, n)?,
                Act::Title(e, unread) => {
                    let rid = fallback_rid(&own, e.number);
                    let row = title_row(MailFolder::Inbox, "", rid, &e, unread);
                    if self.store.mail_of(&self.own).insert(&row)?.is_some() {
                        self.rep.new_personal += 1;
                    }
                }
                Act::Read(b) => {
                    self.check_abort()?;
                    self.report(SyncPhase::RadioPersonal, done, total);
                    self.read_block(&own, &b)?;
                    done += b.len();
                }
            }
        }
        if total > 0 {
            self.report(SyncPhase::RadioPersonal, total, total);
        }
        Ok(())
    }

    /// Liest einen Block `R a-b` und legt die Mails ab. Abgelegt wird nur,
    /// was zu einer angeforderten Listenzeile passt (`read_fits`). Enthält
    /// die Antwort eine Mail, die zu keiner (oder mehrere zur selben) Zeile
    /// passt – etwa eine Trennlinie mit Kopfzeile im Text einer Mail –, wird
    /// der Block verworfen und jede Mail einzeln gelesen (ohne Zerlegen).
    /// Fehlt eine Mail der Liste in der vollständigen Antwort, wird sie als
    /// Titel abgelegt. Bricht die Leitung ab, wird aus dem Block nichts
    /// gespeichert.
    fn read_block(&mut self, own: &str, b: &[DirEntry]) -> Step {
        if b.len() == 1 {
            return self.read_single(own, &b[0]);
        }
        let (a, z) = (b[0].number, b[b.len() - 1].number);
        let out = self.cmd_own(&cmd_read(own, Range::Span(a, z)))?;
        let mails = parse_read(&out);
        let Some(pos) = assign_read(&mails, b) else {
            self.rep.errors.push(format!(
                "Funk: Antwort auf „R {own} {a}-{z}“ enthielt eine nicht angeforderte Mail \
                 (Trennlinie im Text?) – verworfen, Mails einzeln gelesen"
            ));
            for e in b {
                self.check_abort()?;
                self.read_single(own, e)?;
            }
            return Ok(());
        };
        let mut used = vec![false; b.len()];
        for (r, i) in mails.iter().zip(pos) {
            used[i] = true;
            self.store_personal(r, Some(b[i].number))?;
        }
        // Die Box hat geantwortet (Prompt), eine gelistete Mail fehlt aber
        // (unlesbar): als Titel ablegen (Inhalt auf Klick), damit das Fach
        // weitergeht und sie nicht bei jedem Lauf erneut angefordert wird.
        for (i, e) in b.iter().enumerate() {
            if !used[i] {
                self.missing_title(own, e)?;
            }
        }
        Ok(())
    }

    /// `R <own> <n>`: die ganze Antwort ist eine Mail; passt sie nicht zur
    /// Listenzeile (oder fehlt sie), wird nur der Titel abgelegt.
    fn read_single(&mut self, own: &str, e: &DirEntry) -> Step {
        let out = match self.cmd_own(&cmd_read(own, Range::One(e.number))) {
            Err(RadioError::Binary(c)) => {
                // Binärmail ohne `(BIN)` im Titel: als Titel mit Kennzeichen
                // ablegen, damit sie nicht in jedem Lauf wieder gelesen wird.
                let mut b = e.clone();
                b.subject = format!("(BIN) {}", e.subject);
                let row = title_row(MailFolder::Inbox, "", fallback_rid(own, e.number), &b, true);
                if self.store.mail_of(&self.own).insert(&row)?.is_some() {
                    self.rep.new_personal += 1;
                }
                return Err(RadioError::Binary(c).into());
            }
            r => r?,
        };
        match parse_read_single(&out).filter(|r| read_fits(r, e)) {
            Some(r) => self.store_personal(&r, Some(e.number)),
            None => self.missing_title(own, e),
        }
    }

    /// Gelistete Mail kam beim Lesen nicht (passend) an: als Titel ablegen.
    fn missing_title(&mut self, own: &str, e: &DirEntry) -> Step {
        let rid = fallback_rid(own, e.number);
        let row = title_row(MailFolder::Inbox, "", rid, e, true);
        if self.store.mail_of(&self.own).insert(&row)?.is_some() {
            self.rep.new_personal += 1;
        }
        self.rep.errors.push(format!(
            "Funk: Mail Nr. {} „{}“ kam beim Lesen nicht an – nur als Titel abgelegt",
            e.number, e.subject
        ));
        Ok(())
    }

    /// Gelesene persönliche Mail ablegen; doppelte MID → nur Nummer setzen.
    fn store_personal(&mut self, r: &ReadMail, number: Option<i64>) -> Step {
        let rid = match (r.bid.trim(), number) {
            ("", Some(n)) => fallback_rid(&self.own, n),
            ("", None) => {
                self.rep.errors.push(format!(
                    "Funk: „{}“ ohne MID und Nummer – nicht abgelegt",
                    r.subject
                ));
                return Ok(());
            }
            (b, _) => b.to_string(),
        };
        let row = NewMail {
            folder: MailFolder::Inbox,
            board: String::new(),
            remote_id: rid.clone(),
            article_no: number,
            radio_no: None,
            from_addr: r.from.clone(),
            to_addr: r.to.clone(),
            subject: r.subject.clone(),
            date_ms: r.date_ms,
            size: i64::from(r.bytes),
            lines: r.body.lines().count() as i64,
            body: Some(r.body.clone()),
            raw_headers: r.header_lines.join("\n"),
            unread: true,
            raw: sevenplus_raw(&r.body, self.charset),
        };
        if self.store.mail_of(&self.own).insert(&row)?.is_some() {
            self.rep.new_personal += 1;
        } else if let (Some(n), Some(id)) = (
            number,
            self.store
                .mail_of(&self.own)
                .find_rid(MailFolder::Inbox, "", &rid)?,
        ) {
            // schon da (z. B. über POP3): Nummer merken, sonst liest jeder
            // Lauf sie erneut
            self.store.mail_set_article_no(id, n)?;
        }
        Ok(())
    }
}

/// Ordnet die gelesenen Mails den angeforderten Listenzeilen zu (Index der
/// Zeile je Mail). Der Reihe nach, wenn Anzahl und jede Stelle passen; sonst
/// je Zeile die einzige passende Mail. `None`, wenn eine Mail zu keiner
/// Zeile eindeutig passt (dann ist die Antwort nicht vertrauenswürdig).
fn assign_read(mails: &[ReadMail], b: &[DirEntry]) -> Option<Vec<usize>> {
    if mails.len() == b.len() && mails.iter().zip(b).all(|(r, e)| read_fits(r, e)) {
        return Some((0..b.len()).collect());
    }
    let mut pos = Vec::with_capacity(mails.len());
    for r in mails {
        let fits: Vec<usize> = (0..b.len()).filter(|&i| read_fits(r, &b[i])).collect();
        // Genau eine Zeile, und keine andere Mail passt auf sie.
        let [i] = fits[..] else {
            return None;
        };
        if mails.iter().filter(|x| read_fits(x, &b[i])).count() != 1 {
            return None;
        }
        pos.push(i);
    }
    Some(pos)
}
