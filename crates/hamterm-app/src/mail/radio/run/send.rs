//! Funk-Abgleich, Schritt Postausgang: `S`-Dialog je Mail.

use super::*;

/// Text einer Mail im Postausgang für die Box.
enum OutText {
    Lines(Vec<String>),
    Raw(Vec<Vec<u8>>),
}

/// Rohtext in Zeilen (CR, LF oder CRLF als Ende), je mit CR.
pub(crate) fn raw_lines(raw: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut cur = Vec::new();
    let mut after_cr = false;
    for &b in raw {
        match b {
            b'\r' => {
                cur.push(b'\r');
                out.push(std::mem::take(&mut cur));
                after_cr = true;
            }
            b'\n' if after_cr => after_cr = false,
            b'\n' => {
                cur.push(b'\r');
                out.push(std::mem::take(&mut cur));
            }
            b => {
                after_cr = false;
                cur.push(b);
            }
        }
    }
    if !cur.is_empty() {
        cur.push(b'\r');
        out.push(cur);
    }
    out
}

/// Würde die Box diese Rohzeile als Endmarke, Abbruch oder Befehl lesen?
/// (Regeln wie `defuse_text`, auf Bytes und strenger: beidseitig getrimmt.)
fn raw_line_is_marker(line: &[u8]) -> bool {
    if line.iter().any(|&b| b == 0x1A || b == 0x18) {
        return true;
    }
    let up: Vec<u8> = line.trim_ascii().to_ascii_uppercase();
    up == b"/EX"
        || up == b"/AB"
        || up.ends_with(b"NNNN")
        || up.ends_with(b"***END")
        || up.starts_with(b"//E")
        || up.starts_with(b"#BIN#")
        || up.starts_with(b"#DIDADIT#")
}

/// Name der ZIP-Datei, wenn eine Mail über Funk mehrere Anhänge hat (die
/// Box hält je Mail genau eine Datei).
pub const RADIO_ZIP_NAME: &str = "anhang.zip";

/// Reiner Dateiname ohne Verzeichnisteile; leer, `.` oder `..` wird `anhang`.
fn safe_file_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let base: String = base
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .collect();
    let base = base.trim();
    if base.is_empty() || base == "." || base == ".." {
        "anhang".into()
    } else {
        base.to_string()
    }
}

/// Eine Datei für die Box: der einzige Anhang unverändert, mehrere als ZIP.
pub fn radio_file(files: Vec<(String, Vec<u8>)>) -> Result<(String, Vec<u8>), String> {
    if files.len() == 1 {
        return Ok(files.into_iter().next().unwrap_or_default());
    }
    use std::io::Write;
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let mut used = std::collections::HashSet::new();
    for (i, (name, data)) in files.iter().enumerate() {
        // Gleiche Namen: Nummer davor, sonst überschriebe die zweite die erste.
        let name = if used.insert(name.to_lowercase()) {
            name.clone()
        } else {
            format!("{}_{name}", i + 1)
        };
        w.start_file(name, opts).map_err(|e| e.to_string())?;
        w.write_all(data).map_err(|e| e.to_string())?;
    }
    let out = w.finish().map_err(|e| e.to_string())?.into_inner();
    Ok((RADIO_ZIP_NAME.to_string(), out))
}

/// Ziel für `S` mit den Regeln des SMTP-Wegs (`smtp_address`): `CALL` bzw.
/// `CALL@BBS`, groß. Ohne `@` bleibt es beim Rufzeichen (die Box kennt den
/// Weg), sonst Fehlertext.
pub(crate) fn radio_address(input: &str) -> Result<String, String> {
    if input.contains('@') {
        smtp_address(input, "").map(|a| a.to_ascii_uppercase())
    } else {
        // Heimat-Box nur als Platzhalter für die Prüfung des Rufzeichens
        smtp_address(input, "BOX")?;
        Ok(input.trim().to_ascii_uppercase())
    }
}

impl Run<'_, '_> {
    pub(super) fn send_outbox(&mut self) -> Step {
        let out = self.store.mail_of(&self.own).outbox_sendable()?;
        // Nur „Jetzt holen“: nur die zum Senden über Funk freigegebenen Mails.
        let out: Vec<_> = out
            .into_iter()
            .filter(|m| self.scope == RadioScope::Full || m.fetch_pending)
            .collect();
        let total = out.len();
        for (i, listed) in out.iter().enumerate() {
            self.check_abort()?;
            self.report_mail(SyncPhase::RadioSend, i, total, Some(listed.id));
            // Erst sperren, dann neu lesen: Änderungen bis hierher gehen mit,
            // gelöschte oder angehaltene Mails nicht.
            (self.sending)(Some(listed.id));
            let res = self.send_listed(listed.id);
            (self.sending)(None);
            match res {
                Ok(()) => {}
                Err(StepErr::Radio(e)) => return Err(e.into()),
                // Speicherfehler bei einer Mail: übrige trotzdem senden
                Err(e) => self
                    .rep
                    .errors
                    .push(format!("Funk: „{}“: {e}", listed.subject)),
            }
        }
        if total > 0 {
            self.report(SyncPhase::RadioSend, total, total);
        }
        Ok(())
    }

    /// Mail `id` aus der festen Liste in ihrer aktuellen Fassung senden.
    fn send_listed(&mut self, id: i64) -> Step {
        let Some(m) = self.store.mail_get_visible(id)? else {
            return Ok(());
        };
        if m.folder != MailFolder::Outbox || m.held {
            return Ok(());
        }
        if m.has_attachment {
            // Anhang über Funk nur auf Wunsch (Freigabe): belegt den Kanal
            // lange. Sonst wartet die Mail auf TCP.
            if !m.fetch_pending {
                self.rep.held_for_tcp += 1;
                return Ok(());
            }
            return self.send_with_file(&m);
        }
        self.send_one(&m)
    }

    /// Mail mit Anhang: Text im `S`-Dialog, dann statt der Endmarke die Datei
    /// per DIDADIT (mehrere Anhänge als eine ZIP-Datei); die Box speichert
    /// sie als Binärmail (Mitschnitt 05.12.2026).
    fn send_with_file(&mut self, m: &MailMessage) -> Step {
        let headers = self.store.mail_raw_headers(m.id)?.unwrap_or_default();
        let body = m.body.as_deref().unwrap_or("");
        let Some(v) = crate::mail::mime::view(&headers, body) else {
            return self.send_fail(m, "Anhang der Mail nicht lesbar");
        };
        let mut files = Vec::new();
        for a in &v.attachments {
            match crate::mail::mime::attachment(&headers, body, a.index) {
                Some((a, data)) => files.push((a.name, data)),
                None => return self.send_fail(m, &format!("Anhang „{}“ nicht lesbar", a.name)),
            }
        }
        if files.is_empty() {
            return self.send_fail(m, "Anhang der Mail nicht lesbar");
        }
        let (name, data) = match radio_file(files) {
            Ok(f) => f,
            Err(e) => return self.send_fail(m, &format!("ZIP-Datei nicht möglich: {e}")),
        };
        // Eigener Ordner mit Zufallsnamen (nur für diesen Benutzer), darin nur
        // der reine Dateiname: kein Pfad aus der Mail, keine vorhersagbare Stelle.
        let name = safe_file_name(&name);
        let dir = tempfile::Builder::new()
            .prefix("hamterm-funk-")
            .tempdir()
            .map_err(|e| StepErr::Msg(format!("Datei für die Box nicht anlegbar: {e}")))?;
        let path = dir.path().join(&name);
        let written = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .and_then(|mut f| std::io::Write::write_all(&mut f, &data));
        if let Err(e) = written {
            return Err(StepErr::Msg(format!(
                "Datei für die Box nicht anlegbar: {e}"
            )));
        }
        let text = OutText::Lines(defuse_text(&v.text));
        // `dir` räumt beim Verlassen auf.
        self.send_dialog(m, &m.subject, &text, Some(&path))
    }

    fn send_fail(&mut self, m: &MailMessage, text: &str) -> Step {
        self.store.mail_sent_err(m.id, text)?;
        self.rep
            .errors
            .push(format!("Funk: „{}“: {text}", m.subject));
        Ok(())
    }

    /// Zustellung unklar: wie beim SMTP-Weg angehalten, nie automatisch
    /// erneut gesendet.
    fn send_hold(&mut self, m: &MailMessage, detail: &str) -> Step {
        let text = MailError::Unconfirmed(detail.to_string()).to_string();
        self.store.mail_hold(m.id, &text)?;
        self.rep
            .errors
            .push(format!("Funk: „{}“: {text}", m.subject));
        Ok(())
    }

    /// Leitungsfehler nach Beginn des Textes: Mail anhalten und den Lauf
    /// beenden – auch wenn das Anhalten scheitert (die Box steht evtl. noch
    /// im Texteingabe-Modus).
    fn hold_and_end(&mut self, m: &MailMessage, e: RadioError) -> Step {
        if let Err(se) = self.send_hold(m, &e.to_string()) {
            self.rep.errors.push(format!("Funk: „{}“: {se}", m.subject));
        }
        Err(e.into())
    }

    fn send_one(&mut self, m: &MailMessage) -> Step {
        if let Err(e) = radio_address(&m.to_addr) {
            return self.send_fail(m, &e);
        }
        if m.encrypted && !m.has_raw {
            return self.send_fail(m, "Umschlag der geschützten Mail fehlt");
        }
        // 7plus-Teile und gesicherte Mails: Rohbytes unverändert, sonst Text
        // mit entschärften Endmarken.
        let (text, subject) = if m.has_raw {
            let Some(raw) = self.store.mail_raw(m.id)? else {
                return self.send_fail(m, "Rohtext der Mail fehlt");
            };
            let subject = if m.encrypted {
                crate::mail::crypt::outer_subject(&String::from_utf8_lossy(&raw))
            } else {
                m.subject.clone()
            };
            let lines = raw_lines(&raw);
            if lines.iter().any(|l| raw_line_is_marker(l)) {
                // Rohbytes dürfen nicht verändert werden: nur über TCP
                self.rep.held_for_tcp += 1;
                self.rep.errors.push(format!(
                    "Funk: „{}“ enthält eine Zeile, die die Box als Befehl lesen würde – wartet auf TCP",
                    m.subject
                ));
                return Ok(());
            }
            (OutText::Raw(lines), subject)
        } else {
            let body = m.body.as_deref().unwrap_or("");
            (OutText::Lines(defuse_text(body)), m.subject.clone())
        };
        self.send_dialog(m, &subject, &text, None)
    }

    /// `S`-Dialog: Ziel, Betreff, Text; Ende mit `/EX` bzw. mit der Datei.
    fn send_dialog(
        &mut self,
        m: &MailMessage,
        subject: &str,
        text: &OutText,
        file: Option<&std::path::Path>,
    ) -> Step {
        let to = match radio_address(&m.to_addr) {
            Ok(to) => to,
            Err(e) => return self.send_fail(m, &e),
        };
        let mut subject = radio_subject(subject);
        if subject.trim().is_empty() {
            subject = "-".into();
        }
        let own = self.own.clone();
        let at_prompt = |b: &str| prompt_dir(b).is_some_and(|d| d.eq_ignore_ascii_case(&own));

        self.in_send = true;
        self.d.send(&cmd_send(&to))?;
        let reply = self
            .d
            .wait_for(&|b: &str| title_prompt(b) || at_prompt(b), self.t.command)?;
        if !title_prompt(&reply) {
            self.in_send = false;
            return self.send_refused(m, &reply);
        }
        self.d.send(&subject)?;
        let reply = self
            .d
            .wait_for(&|b: &str| text_prompt(b) || at_prompt(b), self.t.command)?;
        if !text_prompt(&reply) {
            self.in_send = false;
            return self.send_refused(m, &reply);
        }
        // Ab hier kann die Box die Mail haben: jeder Fehler → angehalten.
        if let Err(e) = self.send_text(text, file.is_none()) {
            return self.hold_and_end(m, e);
        }
        let reply = match file {
            None => self.d.wait_prompt_in(self.t.command, Some(&own)),
            Some(path) => {
                let r = self
                    .d
                    .send_file(path)
                    .and_then(|()| self.d.wait_prompt_in(self.t.command, Some(&own)));
                self.d.end_file();
                if r.is_err() {
                    // Abbruch oder Leitungsfehler mitten in der Übertragung
                    self.d.abort_transfer();
                }
                r
            }
        };
        self.in_send = false;
        match reply {
            Ok((out, _)) => match parse_send_result(&out) {
                SendOutcome::Stored { .. } => match self
                    .store
                    .mail_set_fetch_pending(m.id, false)
                    .and_then(|()| self.store.mail_sent_ok(m.id, self.now_ms))
                {
                    Ok(()) => self.rep.sent += 1,
                    Err(e) => self.rep.errors.push(format!(
                        "Funk: „{}“ gesendet, aber nicht nach Gesendet verschoben: {e}",
                        m.subject
                    )),
                },
                SendOutcome::Rejected(r) => self.send_fail(m, &r)?,
                SendOutcome::Unclear => {
                    self.send_hold(m, &format!("Antwort der Box: {}", first_line(&out)))?
                }
            },
            Err(e) => return self.hold_and_end(m, e),
        }
        Ok(())
    }

    /// Box ist vor dem Text wieder am Prompt: abgelehnt, nichts gesendet.
    fn send_refused(&mut self, m: &MailMessage, reply: &str) -> Step {
        let text = match parse_send_result(reply) {
            SendOutcome::Rejected(r) => r,
            _ => format!(
                "Box hat den Sendebefehl nicht angenommen ({})",
                first_line(reply)
            ),
        };
        self.send_fail(m, &text)
    }

    /// Text senden; mit `end` danach die Endmarke `/EX`.
    fn send_text(&mut self, text: &OutText, end: bool) -> Result<(), RadioError> {
        match text {
            OutText::Lines(lines) => {
                for l in lines {
                    self.d.send(l)?;
                }
            }
            OutText::Raw(lines) => {
                for l in lines {
                    self.d.send_raw(l)?;
                }
            }
        }
        if end {
            self.d.send("/EX")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{radio_address, raw_line_is_marker, raw_lines, safe_file_name};

    #[test]
    fn file_name_has_no_path() {
        assert_eq!(safe_file_name("bild.jpg"), "bild.jpg");
        assert_eq!(safe_file_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_file_name("C:\\x\\a?b.txt"), "ab.txt");
        assert_eq!(safe_file_name(".."), "anhang");
        assert_eq!(safe_file_name("dir/"), "anhang");
    }

    #[test]
    fn raw_markers_are_detected() {
        assert!(raw_line_is_marker(b"/ex\r"));
        assert!(raw_line_is_marker(b" /AB \r"));
        assert!(raw_line_is_marker(b"abcNNNN\r"));
        assert!(raw_line_is_marker(b"x***end\r"));
        assert!(raw_line_is_marker(b"//e quit\r"));
        assert!(raw_line_is_marker(b"#BIN#123\r"));
        assert!(raw_line_is_marker(b"#DIDADIT#\r"));
        assert!(raw_line_is_marker(b"a\x1ab\r"));
        assert!(raw_line_is_marker(b"a\x18b\r"));
        assert!(!raw_line_is_marker(b" go_7+. 001 of 001\r"));
        assert!(!raw_line_is_marker(&[0x80, 0xfc, b'\r']));
    }

    #[test]
    fn radio_address_uses_smtp_rules() {
        assert_eq!(radio_address("oe1abc").unwrap(), "OE1ABC");
        assert_eq!(radio_address(" oe1abc @ oe9box ").unwrap(), "OE1ABC@OE9BOX");
        assert!(radio_address("oe1 abc").is_err());
        assert!(radio_address("oe1abc@").is_err());
    }

    #[test]
    fn raw_lines_end_with_cr() {
        assert_eq!(
            raw_lines(b"a\r\nb\rc\nd"),
            vec![
                b"a\r".to_vec(),
                b"b\r".to_vec(),
                b"c\r".to_vec(),
                b"d\r".to_vec()
            ]
        );
        assert!(raw_lines(b"").is_empty());
    }
}
