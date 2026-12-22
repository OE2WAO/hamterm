//! MBL-Abgleich, Postausgang: `SP`/`SB`-Dialog je Mail, Bestätigung,
//! bei BPQ Prüfung auf zurückgehaltene Mail.

use super::*;
use crate::mail::radio::mbl::{
    cmd_list_one, cmd_send_bulletin, cmd_send_personal, defuse_text, SendResult, END_TEXT,
};
use crate::mail::radio::run::{radio_address, radio_subject, raw_lines};
use crate::mail::MailError;
use crate::store::mail::{MailFolder, MailMessage};

/// Text einer Mail für die Box.
enum OutText {
    Lines(Vec<String>),
    /// Rohbytes je Zeile (mit CR), unverändert gesendet.
    Raw(Vec<Vec<u8>>),
}

/// Gültiges Amateurfunk-Rufzeichen mit Ziffer (SSID egal).
fn is_callsign(s: &str) -> bool {
    hamterm_ax25::Callsign::parse(s.trim())
        .is_ok_and(|c| c.call.bytes().any(|b| b.is_ascii_digit()))
}

/// Sendebefehl zum Empfänger der Mail. Vorne der Name einer bekannten
/// Rubrik (`rubrics`, ohne Groß/Klein) → `SB`; sonst ein Rufzeichen mit
/// Ziffer → `SP`; sonst `SB`.
fn send_command(to_addr: &str, rubrics: &[String]) -> Result<String, String> {
    let to = radio_address(to_addr)?;
    let (name, at) = match to.split_once('@') {
        Some((n, a)) => (n.trim(), Some(a.trim())),
        None => (to.trim(), None),
    };
    let known = rubrics.iter().any(|r| r.trim().eq_ignore_ascii_case(name));
    Ok(if !known && is_callsign(name) {
        cmd_send_personal(name, at)
    } else {
        cmd_send_bulletin(name, at)
    })
}

impl MblRun<'_, '_, '_> {
    pub(super) fn send_outbox(&mut self) -> Step {
        let out = self.store.mail_of(&self.own).outbox_sendable()?;
        // Nur „Jetzt holen“: nur die zum Senden über Funk freigegebenen Mails.
        let out: Vec<MailMessage> = out
            .into_iter()
            .filter(|m| self.scope == RadioScope::Full || m.fetch_pending)
            .collect();
        let total = out.len();
        for (i, listed) in out.iter().enumerate() {
            self.check_abort()?;
            self.report(SyncPhase::RadioSend, i, total, Some(listed.id));
            // Erst sperren, dann neu lesen (wie beim OpenBCM-Ablauf).
            (self.sending)(Some(listed.id));
            let res = self.send_listed(listed.id);
            (self.sending)(None);
            match res {
                Ok(()) => {}
                Err(e @ (StepErr::Radio(_) | StepErr::Stop)) => return Err(e),
                Err(e) => self
                    .rep
                    .errors
                    .push(format!("Funk: „{}“: {e}", listed.subject)),
            }
        }
        if total > 0 {
            self.report(SyncPhase::RadioSend, total, total, None);
        }
        Ok(())
    }

    fn send_listed(&mut self, id: i64) -> Step {
        let Some(m) = self.store.mail_get_visible(id)? else {
            return Ok(());
        };
        if m.folder != MailFolder::Outbox || m.held {
            return Ok(());
        }
        if m.has_attachment {
            // BPQ/FBB nehmen keine Datei im Sendedialog: wartet auf TCP.
            self.rep.held_for_tcp += 1;
            return Ok(());
        }
        if m.encrypted && !m.has_raw {
            return self.send_fail(&m, "Umschlag der geschützten Mail fehlt");
        }
        let rubrics: Vec<String> = self
            .store
            .mail_of(&self.own)
            .groups()?
            .into_iter()
            .map(|g| g.name)
            .collect();
        let cmd = match send_command(&m.to_addr, &rubrics) {
            Ok(c) => c,
            Err(e) => return self.send_fail(&m, &e),
        };
        let (text, subject) = if m.has_raw {
            let Some(raw) = self.store.mail_raw(m.id)? else {
                return self.send_fail(&m, "Rohtext der Mail fehlt");
            };
            let subject = if m.encrypted {
                crate::mail::crypt::outer_subject(&String::from_utf8_lossy(&raw))
            } else {
                m.subject.clone()
            };
            let lines = raw_lines(&raw);
            if lines.iter().any(|l| self.raw_line_is_marker(l)) {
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
            (
                OutText::Lines(defuse_text(self.kind, body)),
                m.subject.clone(),
            )
        };
        self.send_dialog(&m, &cmd, &subject, &text)
    }

    /// Rohzeile (mit CR), die die Box als Befehl, Ende oder Kennung lesen
    /// würde (Regeln von [`defuse_line`]) oder die Steuerzeichen enthält.
    fn raw_line_is_marker(&self, line: &[u8]) -> bool {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.iter().any(|&b| (b < 0x20 && b != b'\t') || b == 0x7f) {
            return true;
        }
        let text: String = line.iter().map(|&b| b as char).collect();
        defuse_line(self.kind, &text) != text
    }

    fn send_fail(&mut self, m: &MailMessage, text: &str) -> Step {
        self.store.mail_sent_err(m.id, text)?;
        self.rep
            .errors
            .push(format!("Funk: „{}“: {text}", m.subject));
        Ok(())
    }

    /// Leitungsfehler nach Beginn des Textes: Mail anhalten (Zustellung
    /// unklar), Lauf endet.
    fn hold_and_end(&mut self, m: &MailMessage, e: RadioError) -> Step {
        let text = MailError::Unconfirmed(e.to_string()).to_string();
        match self.store.mail_hold(m.id, &text) {
            Ok(()) => self
                .rep
                .errors
                .push(format!("Funk: „{}“: {text}", m.subject)),
            Err(se) => self.rep.errors.push(format!("Funk: „{}“: {se}", m.subject)),
        }
        Err(e.into())
    }

    /// `SP`/`SB`, Titel, Text, `/EX`; Bestätigung auswerten.
    fn send_dialog(&mut self, m: &MailMessage, cmd: &str, subject: &str, text: &OutText) -> Step {
        let mut subject = radio_subject(subject);
        if subject.trim().is_empty() {
            subject = "-".into();
        }
        let p = self.p;
        // Kein Sendedialog nach einem Abbruch (danach wäre `B` Titel/Text).
        self.check_abort()?;
        self.in_send = true;
        self.d.send(cmd)?;
        let reply = self.wait(&|b: &str| p.title_prompt(b))?;
        if !p.title_prompt(&reply) {
            self.in_send = false;
            return self.send_refused(m, cmd, &reply);
        }
        self.d.send(&subject)?;
        let reply = self.wait(&|b: &str| p.text_prompt(b))?;
        if !p.text_prompt(&reply) {
            self.in_send = false;
            return self.send_refused(m, cmd, &reply);
        }
        // Ab hier kann die Box die Mail haben: jeder Fehler → angehalten.
        if let Err(e) = self.send_text(text) {
            return self.hold_and_end(m, e);
        }
        // `in_send` bleibt gesetzt, bis die Antwort auf `/EX` da ist: kommt
        // sie nicht (Abbruch, Zeitablauf), steht die Box evtl. noch im
        // Texteingabe-Modus und `B` wäre Text.
        let out = match self.wait(&|_| false) {
            Ok(out) => out,
            Err(e) => return self.hold_and_end(m, e),
        };
        self.in_send = false;
        match p.parse_sent(strip_prompt(&out)) {
            SendResult::Stored { number, .. } => {
                match self
                    .store
                    .mail_set_fetch_pending(m.id, false)
                    .and_then(|()| self.store.mail_sent_ok(m.id, self.now_ms))
                {
                    Ok(()) => self.rep.sent += 1,
                    Err(e) => self.rep.errors.push(format!(
                        "Funk: „{}“ gesendet, aber nicht nach Gesendet verschoben: {e}",
                        m.subject
                    )),
                }
                if let (MblKind::Bpq, Some(n)) = (self.kind, number) {
                    self.held_check(m, n)?;
                }
                Ok(())
            }
            SendResult::Unknown(line) => {
                // Könnte doch angekommen sein: nicht erneut senden, Lauf endet.
                self.store.mail_hold(m.id, UNCONFIRMED)?;
                self.rep.errors.push(format!(
                    "Funk: „{}“: {UNCONFIRMED} (Antwort der Box: „{line}“)",
                    m.subject
                ));
                Err(StepErr::Stop)
            }
        }
    }

    /// Box ist vor dem Text wieder am Prompt: nichts gesendet. Ein Fehlertext
    /// der Box beendet den Lauf.
    fn send_refused(&mut self, m: &MailMessage, cmd: &str, reply: &str) -> Step {
        let out = strip_prompt(reply).to_string();
        let text = match self.p.box_error(&out) {
            Some(line) => line,
            None => format!(
                "Box hat den Sendebefehl nicht angenommen ({})",
                first_line(&out)
            ),
        };
        self.send_fail(m, &text)?;
        self.stop_on_box_error(cmd, &out)
    }

    /// Text und Endmarke senden.
    fn send_text(&mut self, text: &OutText) -> Result<(), RadioError> {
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
        self.d.send(END_TEXT)
    }

    /// BPQ hält Mails neuer Benutzer zurück: unter der bestätigten Nummer
    /// steht dann für den Benutzer nichts.
    fn held_check(&mut self, m: &MailMessage, n: i64) -> Step {
        let c = cmd_list_one(n);
        let out = self.command(&c)?;
        match self.p.parse_list(&out, self.now_ms) {
            Ok(list) if !list.iter().any(|e| e.number == n) => {
                self.rep
                    .hints
                    .push(format!("Funk: „{}“: {HELD_HINT}", m.subject));
            }
            Ok(_) => {}
            Err(line) => self
                .rep
                .errors
                .push(format!("Funk: Antwort auf „{c}“ nicht lesbar („{line}“)")),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::send_command;

    #[test]
    fn send_command_picks_personal_or_bulletin() {
        let none: Vec<String> = vec![];
        let known = vec!["70CM".to_string(), "oevsv".to_string()];
        assert_eq!(send_command("dl1abc", &none).unwrap(), "SP DL1ABC");
        assert_eq!(send_command("OE2WAO", &known).unwrap(), "SP OE2WAO");
        assert_eq!(send_command("OE2WAO-7", &none).unwrap(), "SP OE2WAO-7");
        assert_eq!(
            send_command("DL1ABC @ DB0XYZ", &none).unwrap(),
            "SP DL1ABC @ DB0XYZ"
        );
        assert_eq!(send_command("70CM @ OE", &known).unwrap(), "SB 70CM @ OE");
        assert_eq!(send_command("70CM @ OE", &none).unwrap(), "SP 70CM @ OE");
        assert_eq!(send_command("OEVSV @ OE", &known).unwrap(), "SB OEVSV @ OE");
        assert_eq!(send_command("ALL @ WW", &none).unwrap(), "SB ALL @ WW");
        assert_eq!(send_command("all@ww", &none).unwrap(), "SB ALL @ WW");
        assert!(send_command("a b", &none).is_err());
    }
}
