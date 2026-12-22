//! Winlink-Abgleich eines eigenen Rufzeichens: Postausgang senden,
//! Posteingang holen, Ergebnis im Mail-Speicher ablegen.
//!
//! Die Leitung kommt fertig angemeldet herein (Telnet: [`super::telnet::connect_cms`]);
//! der Abgleich selbst ist vom Transportweg unabhängig (W2: AX.25, W3: VARA).

use std::time::Duration;

use super::b2f::{self, B2fError, Credentials, Exchange, SessionParams};
use super::link::{ByteLink, LinkError};
use super::message::{from_mime, to_mime};
use crate::mail::parse::parse_message;
use crate::settings::MailCharset;
use crate::store::mail::{MailFolder, NewMail};
use crate::store::Store;

/// SID von hamterm im B2F-Handshake (Fähigkeiten wie wl2k-go: B2F, H, M, $).
pub fn sid() -> String {
    format!("[hamterm-{}-B2FHM$]", env!("CARGO_PKG_VERSION"))
}

/// Bericht eines Abgleichs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncReport {
    /// Vom Server angenommen (auch „schon vorhanden“).
    pub sent: u32,
    /// Neu im Posteingang.
    pub received: u32,
    /// Abgelehnt oder zurückgestellt (bleibt mit Fehlertext im Postausgang).
    pub rejected: u32,
    /// Eingehende Nachrichten über [`b2f::MAX_MESSAGE`], abgelehnt („-“).
    pub refused_oversize: u32,
    /// Fehlertext für den Nutzer (ohne Passwort und `;PR:`-Wert).
    pub error: Option<String>,
    /// Übertragene Bytes (gesendet, empfangen).
    pub bytes: (u64, u64),
    /// Steuerzeilen der Sitzung für die Diagnose (`;PR:` unkenntlich).
    pub log: Vec<String>,
}

/// Abgleich über die angemeldete Leitung `link`: Postausgang → B2F →
/// Ergebnis in den Speicher. Bestätigte und vollständig empfangene
/// Nachrichten werden auch nach einem Abbruch gesichert. Schließt die
/// Leitung.
pub fn sync(store: &Store, call: &str, creds: &Credentials, link: &mut dyn ByteLink) -> SyncReport {
    sync_with(store, call, creds, link, &SessionParams::telnet())
}

/// Wie [`sync`] mit Blockgröße und Wartezeit des Transportwegs (Packet:
/// [`SessionParams::packet`]).
pub fn sync_with(
    store: &Store,
    call: &str,
    creds: &Credentials,
    link: &mut dyn ByteLink,
    params: &SessionParams,
) -> SyncReport {
    let mut rep = SyncReport::default();
    let w = store.winlink_of(call);
    let now = now_ms();

    // Postausgang in Winlink-Nachrichten wandeln; nicht wandelbare bleiben
    // mit Fehlertext liegen.
    let outbox = match w.outbox_sendable() {
        Ok(v) => v,
        Err(e) => {
            link.close();
            rep.error = Some(format!("Winlink-Postausgang nicht lesbar: {e}"));
            return rep;
        }
    };
    // Fehler aus Speicher/Postausgang; im Bericht nach dem Sitzungsfehler.
    let mut errors: Vec<String> = Vec::new();
    let mut ex = Exchange::default();
    for m in outbox {
        if m.remote_id.is_empty() {
            // Ohne Mid kein sicherer Abgleich (Doppelversand); nicht senden.
            rep.rejected += 1;
            if let Err(e) = w.set_error(m.id, Some("Nicht sendbar: Nachrichtenkennung fehlt")) {
                errors.push(format!("Winlink-Mails nicht gespeichert: {e}"));
            }
            continue;
        }
        let raw = match store.mail_raw(m.id) {
            Ok(Some(r)) => r,
            Ok(None) => m.body.clone().unwrap_or_default().into_bytes(),
            Err(e) => {
                let text = format!("Winlink-Postausgang nicht lesbar: {e}");
                let _ = w.set_error(m.id, Some(&text));
                errors.push(text);
                continue;
            }
        };
        match from_mime(&raw, &creds.call, &m.remote_id, now) {
            Ok(wl) => ex.outgoing.push((m.id, wl)),
            Err(e) => {
                rep.rejected += 1;
                if let Err(e) = w.set_error(m.id, Some(&format!("Nicht sendbar: {e}"))) {
                    errors.push(format!("Winlink-Mails nicht gespeichert: {e}"));
                }
            }
        }
    }
    let known = match w.known_mids() {
        Ok(k) => k,
        Err(e) => {
            link.close();
            errors.push(format!("Winlink-Posteingang nicht lesbar: {e}"));
            rep.error = Some(errors.join("; "));
            return rep;
        }
    };

    let mut diag = DiagLink::new(link, &creds.password);
    let (res, err) = b2f::run_session_partial_with(&mut diag, creds, ex, &known, &sid(), params);
    rep.bytes = (diag.sent, diag.received);
    rep.log = diag.finish();

    let mut store_err = |e: String| errors.push(format!("Winlink-Mails nicht gespeichert: {e}"));
    for id in res.sent.iter().chain(&res.already) {
        match w.mark_sent(*id) {
            Ok(()) => rep.sent += 1,
            Err(e) => store_err(e),
        }
    }
    for (id, why) in &res.rejected {
        rep.rejected += 1;
        if let Err(e) = w.set_error(*id, Some(why)) {
            store_err(e);
        }
    }
    for m in &res.received {
        let mime = to_mime(m);
        let p = parse_message(&mime, MailCharset::Utf8);
        let row = NewMail {
            folder: MailFolder::Inbox,
            board: String::new(),
            remote_id: m.mid.clone(),
            article_no: None,
            radio_no: None,
            from_addr: p.from,
            to_addr: p.to,
            subject: p.subject,
            date_ms: p.date_ms.or(Some(m.date_ms)),
            size: mime.len() as i64,
            lines: p.body.lines().count() as i64,
            body: Some(p.body),
            raw_headers: p.headers,
            unread: true,
            raw: None,
        };
        match w.insert_received(&row, &m.mid) {
            Ok(Some(_)) => rep.received += 1,
            Ok(None) => {}
            Err(e) => store_err(e),
        }
    }

    if err.is_none() && errors.is_empty() {
        if let Err(e) = w.set_last_sync(now) {
            errors.push(format!("Winlink-Abgleich nicht gespeichert: {e}"));
        }
    }
    // Abgelehnte Übergrößen: Hinweis (zählt nicht als Fehler des Abgleichs).
    if !res.refused_oversize.is_empty() {
        rep.refused_oversize = res.refused_oversize.len() as u32;
        errors.push(format!(
            "{} Nachricht(en) über 8 MB abgelehnt: {}",
            res.refused_oversize.len(),
            res.refused_oversize.join(", ")
        ));
    }
    // Sitzungsfehler zuerst, danach alle übrigen.
    let all: Vec<String> = err.iter().map(error_text).chain(errors).collect();
    if !all.is_empty() {
        rep.error = Some(all.join("; "));
    }
    rep
}

/// „Konto prüfen“: anmelden, nichts tauschen, `FQ`. Schließt die Leitung.
pub fn check_account(creds: &Credentials, link: &mut dyn ByteLink) -> Result<(), B2fError> {
    b2f::login_check(link, creds, &sid())
}

/// Wie [`check_account`] mit eigener Höchstdauer je Warten (Packet).
pub fn check_account_with(
    creds: &Credentials,
    link: &mut dyn ByteLink,
    wait: Duration,
) -> Result<(), B2fError> {
    b2f::login_check_with(link, creds, &sid(), wait)
}

/// Fehlertext für den Nutzer (deutsch, ohne Zugangsdaten).
pub fn error_text(e: &B2fError) -> String {
    match e {
        B2fError::LoginRejected => "Winlink-Anmeldung abgelehnt".into(),
        e => e.to_string(),
    }
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Höchstzahl Zeilen im Diagnoseprotokoll eines Abgleichs.
const MAX_LOG_LINES: usize = 500;
/// Längste Zeile, die noch als Steuerzeile gilt.
const MAX_LOG_LINE: usize = 200;

/// Leitung, die Bytes zählt und Steuerzeilen für die Diagnose mitschreibt
/// (`>` gesendet, `<` empfangen). Blockdaten werden übergangen; der Wert
/// hinter `;PR:` und das Passwort werden nie aufgezeichnet.
struct DiagLink<'a> {
    inner: &'a mut dyn ByteLink,
    password: &'a str,
    sent: u64,
    received: u64,
    out_part: Vec<u8>,
    in_part: Vec<u8>,
    log: Vec<String>,
}

impl<'a> DiagLink<'a> {
    fn new(inner: &'a mut dyn ByteLink, password: &'a str) -> Self {
        DiagLink {
            inner,
            password,
            sent: 0,
            received: 0,
            out_part: Vec::new(),
            in_part: Vec::new(),
            log: Vec::new(),
        }
    }

    fn take_lines(
        part: &mut Vec<u8>,
        data: &[u8],
        dir: char,
        password: &str,
        log: &mut Vec<String>,
    ) {
        for &b in data {
            if b == b'\r' || b == b'\n' {
                if let Some(l) = control_line(part, password) {
                    if log.len() < MAX_LOG_LINES {
                        log.push(format!("{dir} {l}"));
                    }
                }
                part.clear();
            } else if part.len() <= MAX_LOG_LINE {
                part.push(b);
            }
        }
    }

    fn finish(mut self) -> Vec<String> {
        let (op, ip) = (
            std::mem::take(&mut self.out_part),
            std::mem::take(&mut self.in_part),
        );
        for (dir, p) in [('>', op), ('<', ip)] {
            if let Some(l) = control_line(&p, self.password) {
                if self.log.len() < MAX_LOG_LINES {
                    self.log.push(format!("{dir} {l}"));
                }
            }
        }
        self.log
    }
}

/// Steuerzeile aus einem Zeilenstück, sonst `None` (leer, zu lang, nicht
/// druckbar – Blockdaten). `;PR:` wird unkenntlich gemacht.
fn control_line(part: &[u8], password: &str) -> Option<String> {
    if part.is_empty()
        || part.len() > MAX_LOG_LINE
        || !part.iter().all(|b| (0x20..0x7f).contains(b))
    {
        return None;
    }
    let s = String::from_utf8_lossy(part).trim().to_string();
    let control = s.starts_with('F')
        || s.starts_with(';')
        || s.starts_with('[')
        || s.starts_with('*')
        || s.ends_with('>');
    if !control {
        return None;
    }
    if s.to_ascii_uppercase().starts_with(";PR:") {
        return Some(";PR: ***".into());
    }
    if !password.is_empty() && s.contains(password) {
        return Some(s.replace(password, "***"));
    }
    Some(s)
}

impl ByteLink for DiagLink<'_> {
    fn send(&mut self, data: &[u8]) -> Result<(), LinkError> {
        self.inner.send(data)?;
        self.sent += data.len() as u64;
        Self::take_lines(&mut self.out_part, data, '>', self.password, &mut self.log);
        Ok(())
    }

    fn recv(&mut self, wait: Duration) -> Result<Option<Vec<u8>>, LinkError> {
        let r = self.inner.recv(wait)?;
        if let Some(d) = &r {
            self.received += d.len() as u64;
            Self::take_lines(&mut self.in_part, d, '<', self.password, &mut self.log);
        }
        Ok(r)
    }

    fn close(&mut self) {
        self.inner.close();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use zeroize::Zeroizing;

    use super::super::b2f::secure_login_response;
    use super::super::cmssim::CmsSim;
    use super::super::message::{new_mid, WlMessage};
    use super::super::telnet::{connect_cms, TcpByteLink};
    use super::*;

    const CALL: &str = "N0CALL";
    const PW: &str = "Geheim-Passwort-42";

    fn creds(pw: &str) -> Credentials {
        Credentials {
            call: CALL.into(),
            password: Zeroizing::new(pw.into()),
        }
    }

    fn sim() -> (CmsSim, u16) {
        let (s, port) = CmsSim::start();
        s.add_account(CALL, PW);
        (s, port)
    }

    fn link(port: u16) -> TcpByteLink {
        connect_cms("127.0.0.1", port, CALL, Duration::from_secs(5)).unwrap()
    }

    fn store() -> (tempfile::TempDir, Store) {
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(&d.path().join("hamterm.db")).unwrap();
        (d, s)
    }

    fn incoming(mid: &str, subject: &str, body_len: usize) -> WlMessage {
        let mut body = b"Hallo aus dem Simulator\r\n".to_vec();
        body.extend((0..body_len).map(|i| b'a' + (i * 7 % 26) as u8));
        WlMessage {
            mid: mid.into(),
            date_ms: 1_764_999_960_000,
            msg_type: "Private".into(),
            from: "OE1ABC".into(),
            to: vec![CALL.into()],
            cc: vec![],
            subject: subject.into(),
            mbo: "OE1ABC".into(),
            body,
            files: vec![],
        }
    }

    fn queue(s: &Store, subject: &str) -> (i64, String) {
        let mid = new_mid();
        let raw = format!(
            "From: {CALL}\nTo: OE1ABC\nSubject: {subject}\nMIME-Version: 1.0\n\
             Content-Type: text/plain; charset=utf-8\n\nText für {subject}\n"
        );
        let id = s
            .winlink_of(CALL)
            .queue_mime("OE1ABC", subject, raw.as_bytes(), &mid)
            .unwrap();
        (id, mid)
    }

    #[test]
    fn full_sync_sends_and_receives() {
        let (sim, port) = sim();
        sim.deliver(CALL, incoming("INCOMING0001", "Grüße", 100));
        let (_d, s) = store();
        let (id, mid) = queue(&s, "Erste Mail");
        let rep = sync(&s, CALL, &creds(PW), &mut link(port));
        assert_eq!(rep.error, None, "{rep:?}");
        assert_eq!((rep.sent, rep.received, rep.rejected), (1, 1, 0));
        assert!(rep.bytes.0 > 0 && rep.bytes.1 > 0);
        let w = s.winlink_of(CALL);
        assert!(w.outbox_sendable().unwrap().is_empty());
        let sent = w.list(MailFolder::Sent, "", 50).unwrap();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].id, id);
        let inbox = w.list(MailFolder::Inbox, "", 50).unwrap();
        assert_eq!(inbox.len(), 1);
        assert_eq!(inbox[0].remote_id, "INCOMING0001");
        assert_eq!(inbox[0].subject, "Grüße");
        let full = s.mail_get(inbox[0].id).unwrap().unwrap();
        assert!(full.body.unwrap().contains("Hallo aus dem Simulator"));
        // Beim Server angekommen.
        let got = sim.received(CALL);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].mid, mid);
        assert_eq!(got[0].subject, "Erste Mail");
        assert_eq!(got[0].to, vec!["OE1ABC".to_string()]);
        assert_eq!(sim.pending(CALL), 0);
        assert!(w.last_sync().unwrap().is_some());
    }

    #[test]
    fn wrong_password_reports_rejected_and_keeps_outbox() {
        let (sim, port) = sim();
        sim.deliver(CALL, incoming("INCOMING0002", "x", 10));
        let (_d, s) = store();
        let (id, _) = queue(&s, "Bleibt");
        let wrong = "Falsches-Passwort-7";
        let rep = sync(&s, CALL, &creds(wrong), &mut link(port));
        assert_eq!(rep.error.as_deref(), Some("Winlink-Anmeldung abgelehnt"));
        assert_eq!((rep.sent, rep.received), (0, 0));
        let dump = format!("{rep:?}");
        assert!(!dump.contains(wrong) && !dump.contains(PW), "{dump}");
        let w = s.winlink_of(CALL);
        let out = w.outbox_sendable().unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id, id);
        assert_eq!(out[0].error, None);
        assert!(w.last_sync().unwrap().is_none());
        assert!(sim.received(CALL).is_empty());
        assert_eq!(sim.pending(CALL), 1);
    }

    #[test]
    fn drop_mid_block_then_next_sync_fetches() {
        let (sim, port) = sim();
        sim.deliver(CALL, incoming("DROP00000001", "eins", 50));
        sim.deliver(CALL, incoming("DROP00000002", "zwei", 5000));
        sim.drop_next_mid_block();
        let (_d, s) = store();
        let rep = sync(&s, CALL, &creds(PW), &mut link(port));
        assert!(rep.error.is_some(), "{rep:?}");
        assert_eq!(rep.received, 1, "vollständige Nachricht gesichert");
        let w = s.winlink_of(CALL);
        assert!(w.last_sync().unwrap().is_none());
        assert_eq!(sim.pending(CALL), 2, "nichts bestätigt");

        let rep = sync(&s, CALL, &creds(PW), &mut link(port));
        assert_eq!(rep.error, None, "{rep:?}");
        assert_eq!(rep.received, 1);
        let mut mids: Vec<String> = w
            .list(MailFolder::Inbox, "", 50)
            .unwrap()
            .into_iter()
            .map(|m| m.remote_id)
            .collect();
        mids.sort();
        assert_eq!(mids, ["DROP00000001", "DROP00000002"]);
        assert_eq!(sim.pending(CALL), 0);
    }

    #[test]
    fn rejected_stays_in_outbox_with_error() {
        let (sim, port) = sim();
        let (_d, s) = store();
        let (bad_id, bad_mid) = queue(&s, "Abgelehnt");
        let (ok_id, _) = queue(&s, "Angenommen");
        sim.reject_mid(&bad_mid);
        let rep = sync(&s, CALL, &creds(PW), &mut link(port));
        assert_eq!(rep.error, None, "{rep:?}");
        assert_eq!((rep.sent, rep.rejected), (1, 1));
        let w = s.winlink_of(CALL);
        let out = w.outbox_sendable().unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id, bad_id);
        assert!(out[0].error.as_deref().is_some_and(|e| !e.is_empty()));
        assert_eq!(s.mail_get(ok_id).unwrap().unwrap().folder, MailFolder::Sent);
    }

    #[test]
    fn already_there_ends_in_sent() {
        let (sim, port) = sim();
        let (_d, s) = store();
        let (id, _) = queue(&s, "Schon da");
        // Erster Lauf: Server legt die Nachricht ab, trennt aber vor der
        // Bestätigung – sie bleibt im Postausgang.
        sim.drop_after_next_receive();
        let rep = sync(&s, CALL, &creds(PW), &mut link(port));
        assert!(rep.error.is_some(), "{rep:?}");
        assert_eq!(rep.sent, 0);
        assert_eq!(s.mail_get(id).unwrap().unwrap().folder, MailFolder::Outbox);
        assert_eq!(sim.received(CALL).len(), 1);
        // Zweiter Lauf: Server antwortet „-“ (schon vorhanden) → Gesendet.
        let rep = sync(&s, CALL, &creds(PW), &mut link(port));
        assert_eq!(rep.error, None, "{rep:?}");
        assert_eq!((rep.sent, rep.rejected), (1, 0));
        assert!(rep.log.iter().any(|l| l == "< FS -"), "{:?}", rep.log);
        assert_eq!(s.mail_get(id).unwrap().unwrap().folder, MailFolder::Sent);
        assert_eq!(sim.received(CALL).len(), 1, "nicht doppelt");
    }

    #[test]
    fn empty_mid_is_not_sent() {
        let (sim, port) = sim();
        let (_d, s) = store();
        let id = s
            .winlink_of(CALL)
            .queue_mime("OE1ABC", "ohne Mid", b"To: OE1ABC\nSubject: x\n\ny\n", "")
            .unwrap();
        let rep = sync(&s, CALL, &creds(PW), &mut link(port));
        assert_eq!(
            (rep.sent, rep.rejected, rep.error.clone()),
            (0, 1, None),
            "{rep:?}"
        );
        let m = s.mail_get(id).unwrap().unwrap();
        assert_eq!(m.folder, MailFolder::Outbox);
        assert!(m.error.unwrap().contains("Nachrichtenkennung"));
        assert!(sim.received(CALL).is_empty());
    }

    #[test]
    fn check_account_ok_and_rejected() {
        let (sim, port) = sim();
        // Ohne Post: Server antwortet auf „FF“ mit „FQ“.
        let t = std::time::Instant::now();
        assert_eq!(check_account(&creds(PW), &mut link(port)), Ok(()));
        assert!(t.elapsed() < Duration::from_secs(5));
        // Mit Post: Server bietet an, wir nehmen nichts an.
        sim.deliver(CALL, incoming("CHECK0000001", "bleibt liegen", 10));
        let t = std::time::Instant::now();
        assert_eq!(check_account(&creds(PW), &mut link(port)), Ok(()));
        assert!(t.elapsed() < Duration::from_secs(5));
        assert_eq!(
            check_account(&creds("falsch"), &mut link(port)),
            Err(B2fError::LoginRejected)
        );
        // Nichts getauscht.
        assert_eq!(sim.pending(CALL), 1);
    }

    #[test]
    fn second_sync_receives_nothing_new() {
        let (sim, port) = sim();
        sim.deliver(CALL, incoming("ONCE00000001", "einmal", 10));
        let (_d, s) = store();
        queue(&s, "Einmal raus");
        let rep = sync(&s, CALL, &creds(PW), &mut link(port));
        assert_eq!((rep.sent, rep.received, rep.error), (1, 1, None));
        let rep = sync(&s, CALL, &creds(PW), &mut link(port));
        assert_eq!((rep.sent, rep.received, rep.rejected), (0, 0, 0));
        assert_eq!(rep.error, None);
        assert_eq!(sim.received(CALL).len(), 1);
        assert_eq!(
            s.winlink_of(CALL)
                .list(MailFolder::Inbox, "", 50)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn diagnostic_log_hides_login_response() {
        let (_sim, port) = sim();
        let (_d, s) = store();
        queue(&s, "Log");
        let rep = sync(&s, CALL, &creds(PW), &mut link(port));
        assert_eq!(rep.error, None, "{rep:?}");
        let log = rep.log.join("\n");
        assert!(log.contains(";FW: N0CALL"), "{log}");
        assert!(log.contains(";PQ:"), "{log}");
        assert!(log.contains(";PR: ***"), "{log}");
        assert!(log.contains("FC EM "), "{log}");
        assert!(!log.contains(PW));
        // Kein achtstelliger Antwortwert hinter ;PR:.
        for l in rep.log.iter().filter(|l| l.contains(";PR:")) {
            assert!(!l.chars().any(|c| c.is_ascii_digit()), "{l}");
        }
        // Zur Sicherheit: der Wert für eine beliebige Herausforderung taucht
        // nicht auf (die Herausforderung steht im Protokoll).
        let pq = rep
            .log
            .iter()
            .find_map(|l| l.split(";PQ:").nth(1))
            .unwrap()
            .trim()
            .to_string();
        assert!(!log.contains(&secure_login_response(&pq, PW)));
    }

    /// Leitung mit fest vorgegebenen Antworten des Servers.
    struct ScriptLink(std::collections::VecDeque<Vec<u8>>);

    impl ByteLink for ScriptLink {
        fn send(&mut self, _data: &[u8]) -> Result<(), LinkError> {
            Ok(())
        }
        fn recv(&mut self, _wait: Duration) -> Result<Option<Vec<u8>>, LinkError> {
            self.0.pop_front().map(Some).ok_or(LinkError::Closed)
        }
        fn close(&mut self) {}
    }

    #[test]
    fn oversized_incoming_is_reported() {
        let big = format!("FC EM BIGMID000001 100 {} 0", b2f::MAX_MESSAGE + 1);
        let sum: i64 = big.bytes().map(i64::from).sum::<i64>() + i64::from(b'\r');
        let srv = format!("{big}\rF> {:02X}\rFQ\r", (-sum) & 0xff);
        let mut link = ScriptLink(
            vec![
                b"[WL2K-5.0-B2FWIHJM$]\r;PQ: 23753528\rCMS via TEST >\r".to_vec(),
                srv.into_bytes(),
            ]
            .into(),
        );
        let (_d, s) = store();
        let rep = sync(&s, CALL, &creds(PW), &mut link);
        assert_eq!(rep.refused_oversize, 1);
        assert_eq!(rep.received, 0);
        assert_eq!(
            rep.error.as_deref(),
            Some("1 Nachricht(en) über 8 MB abgelehnt: BIGMID000001")
        );
        // Der Abgleich selbst lief durch.
        assert!(s.winlink_of(CALL).last_sync().unwrap().is_some());
    }

    #[test]
    fn sid_carries_version() {
        assert_eq!(
            sid(),
            format!("[hamterm-{}-B2FHM$]", env!("CARGO_PKG_VERSION"))
        );
    }
}
