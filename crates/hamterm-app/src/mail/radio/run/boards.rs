//! Funk-Abgleich, Rubriken: neue Titel, gewünschte Lücken und vorgemerkte
//! Inhalte (auch persönliche Titel aus dem ersten Lauf).

use super::*;

impl Run<'_, '_> {
    pub(super) fn boards(&mut self) -> Step {
        let groups: Vec<MailGroup> = self
            .store
            .mail_of(&self.own)
            .groups()?
            .into_iter()
            .filter(|g| g.subscribed)
            .collect();
        let total = groups.len();
        for (i, g) in groups.iter().enumerate() {
            self.check_abort()?;
            self.report(SyncPhase::RadioBoards, i, total);
            match self.board(g) {
                Ok(()) => {}
                Err(StepErr::Radio(e)) => return Err(e.into()),
                Err(e) => self
                    .rep
                    .errors
                    .push(format!("Funk: Rubrik {}: {e}", g.name)),
            }
        }
        if total > 0 {
            self.report(SyncPhase::RadioBoards, total, total);
        }
        Ok(())
    }

    /// `D <dir> -1`: höchste Nummer und volles Verzeichnis (aus dem Prompt).
    /// Der Prompt ist hier noch unbekannt; er muss im letzten Teil zum
    /// Gruppennamen passen.
    fn open_board(&mut self, group: &str) -> Result<(String, Option<i64>), StepErr> {
        let guess = box_dir_of_group(group);
        let (out, pdir) = self.cmd(&cmd_dir(&guess, Range::Last(1)), None)?;
        let (head, entries) = match parse_dir(&out) {
            DirResult::Entries { dir, entries } => (dir, entries),
            DirResult::Empty => (String::new(), vec![]),
            DirResult::Unknown => {
                return Err(StepErr::Msg(format!(
                    "in der Box nicht vorhanden ({})",
                    first_line(&out)
                )))
            }
        };
        let fits = |d: &str| !d.is_empty() && last_part(d).eq_ignore_ascii_case(last_part(&guess));
        let dir = if fits(&pdir) && !pdir.eq_ignore_ascii_case(&self.own) {
            pdir.to_ascii_uppercase()
        } else if fits(&head) {
            head.to_ascii_uppercase()
        } else if entries.is_empty() {
            guess.clone()
        } else {
            return Err(StepErr::Msg(format!(
                "Box zeigt ein anderes Verzeichnis ({pdir})"
            )));
        };
        let high = entries.iter().map(|e| e.number).max();
        Ok((dir, high))
    }

    fn board(&mut self, g: &MailGroup) -> Step {
        let (dir, high) = self.open_board(&g.name)?;
        let mut name = g.name.clone();
        let mut last = g.last_article;
        let mut max_age = g.max_age_days;
        // Rubrik heißt wie das volle Verzeichnis der Box (`OEVSV` → `VEREINE/OEVSV`)
        let full = group_of_box_dir(&dir);
        if full != name {
            self.store.mail_of(&self.own).group_rename(&name, &full)?;
            name = full;
            if let Some(n) = self
                .store
                .mail_of(&self.own)
                .groups()?
                .into_iter()
                .find(|x| x.name == name)
            {
                last = n.last_article;
                max_age = n.max_age_days;
            }
        }
        self.dirs.insert(name.clone(), dir.clone());
        let Some(h) = high else {
            return Ok(());
        };
        // Umnummeriert (abgelaufene Beiträge, Reorganisation): höchste
        // Nummer unter `last` oder unter `last` steht ein anderer Titel. Dann
        // wie beim ersten Abruf (die neuesten N), Lücken verwerfen (sie
        // nennen alte Nummern) und die Nummern neu zuordnen.
        let renumbered = last > 0
            && (h < last
                || (h > last && !self.number_holds(MailFolder::Board, &name, &dir, last)?));
        if renumbered {
            self.store.mail_of(&self.own).gaps_clear(&name)?;
            last = 0;
        }
        if h <= last {
            return Ok(());
        }
        // höchstens N neueste; was dazwischen fehlt, wird Lücke (nicht beim
        // ersten Abruf)
        let n = self.titles;
        let from = if last > 0 && h - last <= n {
            last + 1
        } else {
            (h - n + 1).max(1)
        };
        if last > 0 && from > last + 1 {
            self.store
                .mail_of(&self.own)
                .gap_add(&name, last + 1, from - 1)?;
        }
        let out = self.cmd(&cmd_dir(&dir, Range::From(from)), Some(&dir))?.0;
        let entries = board_entries(&out)?;
        if renumbered {
            self.renumber(MailFolder::Board, &name, &name, &entries)?;
        }
        // Höchstalter wie im TCP-Weg (`sync_group`): Grenze = jetzt − Tage,
        // auch bei 0 (dann nur Titel von heute). Die Liste nennt nur das
        // Datum: ein Titel zählt bis zum Ende seines Tages.
        let cutoff = Some(self.now_ms - i64::from(max_age) * DAY_MS);
        let added = self.store_titles(&name, &entries, cutoff, true)?;
        self.rep.new_board += added;
        self.store.mail_of(&self.own).group_set_last(&name, h)?;
        Ok(())
    }

    /// Titel ohne Inhalt ablegen (Ersatzkennung, Nummer); schon vorhandene
    /// Nummern und zu alte überspringen.
    fn store_titles(
        &mut self,
        group: &str,
        entries: &[DirEntry],
        cutoff: Option<i64>,
        unread: bool,
    ) -> Result<u32, StepErr> {
        let mut added = 0;
        for e in entries {
            if cutoff.is_some_and(|c| entry_ms(e) + DAY_MS <= c) {
                continue;
            }
            // Nummer = NNTP-Artikelnummer: schon da (z. B. über NNTP) → überspringen
            if self
                .store
                .mail_of(&self.own)
                .find_article(MailFolder::Board, group, e.number)?
                .is_some()
            {
                continue;
            }
            let rid = fallback_rid(group, e.number);
            let row = title_row(MailFolder::Board, group, rid, e, unread);
            if self.store.mail_of(&self.own).insert(&row)?.is_some() {
                added += 1;
            }
        }
        Ok(added)
    }

    /// Verzeichnis einer Rubrik und der zu erwartende Prompt (unbekannt,
    /// wenn die Rubrik in diesem Lauf nicht gelistet wurde).
    fn dir_of(&self, group: &str) -> (String, Option<String>) {
        match self.dirs.get(group) {
            Some(d) => (d.clone(), Some(d.clone())),
            None => (box_dir_of_group(group), None),
        }
    }

    // ------------------------------------------------------------ Lücken

    /// Lücken mit `want 1` (oberster Block zu N) bzw. `want 2` (ganz, in
    /// Blöcken zu 100).
    pub(super) fn gaps(&mut self) -> Step {
        for gap in self.store.mail_of(&self.own).gaps_wanted()? {
            self.check_abort()?;
            let (dir, expect) = self.dir_of(&gap.board);
            let blocks: Vec<(i64, i64)> = if gap.want >= 2 {
                let mut v = vec![];
                let mut hi = gap.hi;
                while hi >= gap.lo {
                    let lo = (hi - GAP_BLOCK + 1).max(gap.lo);
                    v.push((lo, hi));
                    hi = lo - 1;
                }
                v
            } else {
                vec![((gap.hi - self.titles + 1).max(gap.lo), gap.hi)]
            };
            match self.fill_gap(&gap, &dir, expect.as_deref(), &blocks) {
                Ok(()) => {}
                Err(StepErr::Radio(e)) => return Err(e.into()),
                Err(e) => self
                    .rep
                    .errors
                    .push(format!("Funk: Rubrik {}: {e}", gap.board)),
            }
        }
        Ok(())
    }

    /// Blöcke einer Lücke listen und ablegen (von oben).
    fn fill_gap(
        &mut self,
        gap: &MailGap,
        dir: &str,
        expect: Option<&str>,
        blocks: &[(i64, i64)],
    ) -> Step {
        for &(lo, hi) in blocks {
            self.check_abort()?;
            let out = self.cmd(&cmd_dir(dir, Range::Span(lo, hi)), expect)?.0;
            let entries = board_entries(&out)?;
            self.rep.new_board += self.store_titles(&gap.board, &entries, None, false)?;
            self.store.mail_of(&self.own).gap_fill(&gap.board, lo, hi)?;
        }
        // „nächsten Block“ erledigt: Rest der Lücke nur noch anzeigen
        if let Some(&(lo, _)) = blocks.last() {
            if gap.want == 1 && lo > gap.lo {
                self.store
                    .mail_of(&self.own)
                    .gap_want(&gap.board, gap.lo, 0)?;
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------ Inhalte

    pub(super) fn pending(&mut self) -> Step {
        let list = self.store.mail_of(&self.own).fetch_pending()?;
        let total = list.len();
        for (i, m) in list.iter().enumerate() {
            self.check_abort()?;
            self.report_mail(SyncPhase::RadioFetch, i, total, Some(m.id));
            match self.fetch_one(m) {
                Ok(()) => {}
                Err(StepErr::Radio(e)) => {
                    // Box antwortet nicht bzw. startet DIDADIT: Vormerkung
                    // aufheben, sonst kommt dieselbe Mail in jedem Lauf wieder.
                    if matches!(e, RadioError::Timeout(_) | RadioError::Binary(_)) {
                        self.store.mail_set_fetch_pending(m.id, false)?;
                    }
                    if matches!(e, RadioError::Binary(_)) && !is_binary_title(&m.subject) {
                        self.store
                            .mail_set_subject(m.id, &format!("(BIN) {}", m.subject))?;
                    }
                    return Err(e.into());
                }
                Err(e) => {
                    self.rep.errors.push(format!("Funk: „{}“: {e}", m.subject));
                }
            }
        }
        if total > 0 {
            self.report(SyncPhase::RadioFetch, total, total);
        }
        Ok(())
    }

    /// `R <dir> <nr>`; passt die Mail (Absender, Tag, Betreff), Text und Kopf
    /// speichern und die Ersatzkennung durch die BID/MID ersetzen.
    fn fetch_one(&mut self, m: &MailMessage) -> Step {
        let (dir, expect, scope) = match m.folder {
            MailFolder::Inbox => (self.own.clone(), Some(self.own.clone()), self.own.clone()),
            MailFolder::Board => {
                let (d, e) = self.dir_of(&m.board);
                (d, e, m.board.clone())
            }
            _ => {
                self.store.mail_set_fetch_pending(m.id, false)?;
                return Ok(());
            }
        };
        let Some(n) = m.article_no else {
            self.store.mail_set_fetch_pending(m.id, false)?;
            return Err(StepErr::Msg("keine Nummer in der Box bekannt".into()));
        };
        if is_binary_title(&m.subject) {
            return self.fetch_binary(m, &dir, expect.as_deref(), &scope, n);
        }
        let out = self
            .cmd(&cmd_read(&dir, Range::One(n)), expect.as_deref())?
            .0;
        // Eine Mail angefordert: die ganze Antwort ist diese Mail (eine
        // Trennlinie mit Kopfzeile im Text bleibt Text).
        let read = parse_read_single(&out);
        let Some(r) = read.as_ref().filter(|r| read_fits_message(r, m)) else {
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
        if let Some(raw) = sevenplus_raw(&r.body, self.charset) {
            self.store.mail_set_raw(m.id, &raw)?;
        }
        let mut id = m.id;
        if !r.bid.trim().is_empty() && is_fallback_rid(&scope, &m.remote_id) {
            id = self.store.mail_adopt_rid(m.id, r.bid.trim())?;
        }
        self.store.mail_set_fetch_pending(id, false)?;
        Ok(())
    }
}

impl Run<'_, '_> {
    /// Binärmail (angefordert): `R` mit erlaubtem DIDADIT; die Engine legt
    /// die Datei im Download-Ordner ab. Danach wird die Mail mit der Datei als
    /// Anhang gespeichert. Sendet die Box doch Text, gilt die Antwort wie
    /// bei einer Textmail.
    fn fetch_binary(
        &mut self,
        m: &MailMessage,
        dir: &str,
        expect: Option<&str>,
        scope: &str,
        n: i64,
    ) -> Step {
        // Vormerkung zuerst aufheben: bricht die Leitung ab, beginnt nicht
        // jeder Lauf von selbst eine lange Übertragung.
        self.store.mail_set_fetch_pending(m.id, false)?;
        self.d.set_binary(true)?;
        let res = self.cmd(&cmd_read(dir, Range::One(n)), expect);
        let _ = self.d.set_binary(false);
        let t = self.d.transfer();
        let out = match res {
            Ok((out, _)) => out,
            Err(e) => {
                if t.as_ref().is_some_and(|t| {
                    matches!(
                        t.state,
                        crate::TransferState::Waiting | crate::TransferState::Running
                    )
                }) {
                    // Abbruch oder Fehler mitten in der Übertragung: DIDADIT
                    // abbrechen, die Teildatei bleibt zum Fortsetzen.
                    self.d.abort_transfer();
                    let _ = self.d.wait_prompt_in(self.t.quit, expect);
                }
                return Err(e.into());
            }
        };
        let read = parse_read_single(&out);
        let Some(r) = read.as_ref().filter(|r| read_fits_message(r, m)) else {
            return Err(StepErr::Msg(format!(
                "unter Nummer {n} steht in der Box eine andere oder keine Mail mehr"
            )));
        };
        // Empfangene Datei: kommt als Anhang in die Mail und wird danach aus
        // dem Download-Ordner entfernt (gespeichert wird erst auf Wunsch, wie
        // bei TCP).
        let mut received: Option<String> = None;
        let (headers, body) = match t {
            None => (r.header_lines.join("\n"), r.body.clone()),
            Some(t) if t.state == crate::TransferState::Done => {
                let data = std::fs::read(&t.path)
                    .map_err(|e| StepErr::Msg(format!("Datei {} nicht lesbar: {e}", t.path)))?;
                // Text der Mail steht vor der DIDADIT-Ankündigung; die Datei
                // wird Anhang.
                received = Some(t.path.clone());
                let text = binary_mail_text(&r.body);
                let boundary = crate::mail::mime::new_boundary();
                let (mime, body) = crate::mail::mime::build_mixed(
                    &text,
                    "utf-8",
                    &[crate::mail::mime::OutFile {
                        name: &t.name,
                        data: &data,
                    }],
                    &boundary,
                );
                (format!("{}\n{mime}", r.header_lines.join("\n")), body)
            }
            Some(t) => {
                return Err(StepErr::Msg(format!(
                    "Übertragung nicht vollständig: {}",
                    t.message.unwrap_or_else(|| format!("{:?}", t.state))
                )));
            }
        };
        self.store.mail_set_article(m.id, &body, &headers)?;
        if let Some(p) = received {
            // Erst nach dem Speichern in der Mail; scheitert das Löschen,
            // bleibt die Datei eben liegen.
            let _ = std::fs::remove_file(p);
        }
        let subject = strip_binary_title(&r.subject).trim().to_string();
        if !subject.is_empty() && subject != m.subject {
            self.store.mail_set_subject(m.id, &subject)?;
        }
        if !r.bid.trim().is_empty() && is_fallback_rid(scope, &m.remote_id) {
            self.store.mail_adopt_rid(m.id, r.bid.trim())?;
        }
        Ok(())
    }
}

/// Listenzeilen einer Rubrik; unlesbare Antwort ist ein Fehler.
fn board_entries(out: &str) -> Result<Vec<DirEntry>, StepErr> {
    match parse_dir(out) {
        DirResult::Entries { entries, .. } => Ok(entries),
        DirResult::Empty => Ok(vec![]),
        DirResult::Unknown => Err(StepErr::Msg(format!(
            "Liste nicht lesbar ({})",
            first_line(out)
        ))),
    }
}
