//! Winlink-Bereich des Mail-Spiegels eines eigenen Rufzeichens
//! ([`WinlinkScope`]): Zeilen mit `account = 'winlink'` in `mail_messages`.
//! Ordner Posteingang, Postausgang und Gesendet (keine Rubriken,
//! `board = ''`); die Kennung `remote_id` ist die Winlink-`Mid`.

use std::collections::HashSet;

use rusqlite::{params, OptionalExtension};

use super::drafts::{self, DraftData};
use super::mail::{
    columns, enc_flag, like_escape, line_count, now_ms, row_to_message, MailAccount, MailCounts,
    MailFolder, MailMessage, NewMail,
};
use super::mail_scope::{MSG_NO_CALL, NO_CALL};
use super::{map_err, Store};

/// Schlüssel in `mail_meta`: letzter erfolgreicher Winlink-Abgleich (ms)
/// des Rufzeichens `call`. Endet auf `:<CALL>`, damit Rufzeichen umziehen
/// und Löschen ihn wie die übrigen Schlüssel des Rufzeichens erfassen.
pub(super) fn winlink_sync_key(call: &str) -> String {
    format!("winlink_last_sync_ms:{call}")
}

/// Winlink-Mails eines eigenen Rufzeichens (Grundrufzeichen, groß).
pub struct WinlinkScope<'a> {
    store: &'a Store,
    call: String,
}

impl Store {
    /// Winlink-Bereich des eigenen Rufzeichens `call` (SSID und Groß/klein
    /// egal, wie [`Store::mail_of`]).
    pub fn winlink_of(&self, call: &str) -> WinlinkScope<'_> {
        WinlinkScope {
            store: self,
            call: crate::own_calls::base_call(call),
        }
    }
}

impl WinlinkScope<'_> {
    /// Grundrufzeichen dieses Bereichs (leer, wenn keins angegeben war).
    pub fn call(&self) -> &str {
        &self.call
    }

    /// Bindewert zum Lesen/Ändern: ohne Rufzeichen einer, der nie passt.
    fn key(&self) -> &str {
        if self.call.is_empty() {
            NO_CALL
        } else {
            &self.call
        }
    }

    /// Bindewert zum Anlegen: ohne Rufzeichen ein Fehler.
    fn wkey(&self) -> Result<&str, String> {
        if self.call.is_empty() {
            Err(MSG_NO_CALL.into())
        } else {
            Ok(&self.call)
        }
    }

    fn conn(&self) -> &rusqlite::Connection {
        &self.store.conn
    }

    /// Empfangene Nachricht in den Posteingang (Ordner und Rubrik aus `m`
    /// zählen nicht, Kennung ist `mid`); `None`, wenn die `Mid` im
    /// Posteingang schon vorhanden ist (auch lokal gelöscht).
    pub fn insert_received(&self, m: &NewMail, mid: &str) -> Result<Option<i64>, String> {
        let call = self.wkey()?;
        let n = self
            .conn()
            .execute(
                "INSERT OR IGNORE INTO mail_messages (own_call, account, folder, board, \
                 remote_id, from_addr, to_addr, subject, date_ms, size, lines, body, \
                 raw_headers, unread, created_ms, raw_body, encrypted) \
                 VALUES (?1, 'winlink', 'inbox', '', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, \
                 ?11, ?12, ?13, ?14)",
                params![
                    call,
                    mid,
                    m.from_addr,
                    m.to_addr,
                    m.subject,
                    m.date_ms,
                    m.size,
                    m.lines,
                    m.body,
                    m.raw_headers,
                    m.unread,
                    now_ms(),
                    m.raw,
                    enc_flag(m.body.as_deref()),
                ],
            )
            .map_err(map_err)?;
        Ok((n > 0).then(|| self.conn().last_insert_rowid()))
    }

    /// Bekannte `Mid`s des Posteingangs, auch lokal gelöschte (sie werden
    /// nicht erneut geholt). Gesendet zählt nicht: eine Mail an das eigene
    /// Winlink-Konto trägt dieselbe `Mid` und soll ankommen.
    pub fn known_mids(&self) -> Result<HashSet<String>, String> {
        let mut st = self
            .conn()
            .prepare(
                "SELECT remote_id FROM mail_messages WHERE own_call = ?1 \
                 AND account = 'winlink' AND folder = 'inbox'",
            )
            .map_err(map_err)?;
        let rows = st
            .query_map([self.key()], |r| r.get::<_, String>(0))
            .map_err(map_err)?;
        rows.collect::<Result<_, _>>().map_err(map_err)
    }

    /// Neue Nachricht in den Postausgang. `raw_mime` ist die fertige
    /// Nachricht (wird unverändert gesendet, `raw_body`); `body` erhält ihr
    /// Textabbild, `raw_headers` ihre Kopfzeilen (bis zur ersten Leerzeile),
    /// wie bei [`super::MailScope::queue_mime`]. `to` ist nur die Anzeige
    /// der Empfänger für die Liste; die echten Empfänger stehen im Kopf.
    pub fn queue_mime(
        &self,
        to: &str,
        subject: &str,
        raw_mime: &[u8],
        mid: &str,
    ) -> Result<i64, String> {
        let call = self.wkey()?;
        let text = String::from_utf8_lossy(raw_mime);
        let headers = header_block(&text);
        let now = now_ms();
        self.conn()
            .execute(
                "INSERT INTO mail_messages (own_call, account, folder, board, remote_id, \
                 to_addr, subject, date_ms, size, lines, body, raw_headers, created_ms, \
                 raw_body) VALUES (?1, 'winlink', 'outbox', '', ?2, ?3, ?4, ?5, ?6, ?7, ?8, \
                 ?9, ?5, ?10)",
                params![
                    call,
                    mid,
                    to,
                    subject,
                    now,
                    raw_mime.len() as i64,
                    line_count(&text),
                    text.as_ref(),
                    headers,
                    raw_mime,
                ],
            )
            .map_err(map_err)?;
        Ok(self.conn().last_insert_rowid())
    }

    /// Nachrichten im Postausgang samt Text, die gesendet werden dürfen
    /// (ohne angehaltene), älteste zuerst.
    pub fn outbox_sendable(&self) -> Result<Vec<MailMessage>, String> {
        let sql = format!(
            "SELECT {} FROM mail_messages WHERE own_call = ?1 AND account = 'winlink' \
             AND folder = 'outbox' AND held = 0 ORDER BY id",
            columns(true)
        );
        let mut st = self.conn().prepare(&sql).map_err(map_err)?;
        let rows = st
            .query_map([self.key()], row_to_message)
            .map_err(map_err)?;
        rows.collect::<Result<_, _>>().map_err(map_err)
    }

    /// Vom Server angenommen: Postausgang → Gesendet (Fehlertext gelöscht).
    /// Zeilen anderer Konten/Rufzeichen bleiben unberührt.
    pub fn mark_sent(&self, id: i64) -> Result<(), String> {
        self.conn()
            .execute(
                "UPDATE mail_messages SET folder = 'sent', date_ms = ?3, error = NULL, \
                 unread = 0, held = 0 WHERE id = ?1 AND own_call = ?2 \
                 AND account = 'winlink' AND folder = 'outbox'",
                params![id, self.key(), now_ms()],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Fehlertext einer Nachricht im Postausgang setzen (`None` löscht ihn).
    pub fn set_error(&self, id: i64, err: Option<&str>) -> Result<(), String> {
        self.conn()
            .execute(
                "UPDATE mail_messages SET error = ?3 WHERE id = ?1 AND own_call = ?2 \
                 AND account = 'winlink' AND folder = 'outbox'",
                params![id, self.key(), err],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Nur lokal löschen (der CMS löscht zugestellte Nachrichten selbst; nie
    /// `delete_pending`): Posteingang und Gesendet bleiben als gelöschte
    /// Marke (die `Mid` bleibt bekannt), Postausgang und Entwürfe werden ganz
    /// entfernt.
    /// `false`, wenn `id` keine Winlink-Zeile dieses Rufzeichens ist.
    pub fn delete_local(&self, id: i64) -> Result<bool, String> {
        let tx = self.store.write_tx()?;
        let folder: Option<String> = tx
            .query_row(
                "SELECT folder FROM mail_messages WHERE id = ?1 AND own_call = ?2 \
                 AND account = 'winlink'",
                params![id, self.key()],
                |r| r.get(0),
            )
            .optional()
            .map_err(map_err)?;
        let n = match folder.as_deref().map(MailFolder::parse) {
            None => 0,
            Some(MailFolder::Outbox | MailFolder::Drafts) => tx
                .execute("DELETE FROM mail_messages WHERE id = ?1", [id])
                .map_err(map_err)?,
            Some(_) => tx
                .execute(
                    "UPDATE mail_messages SET deleted = 1, unread = 0 WHERE id = ?1",
                    [id],
                )
                .map_err(map_err)?,
        };
        tx.commit().map_err(map_err)?;
        Ok(n > 0)
    }

    /// Liste ohne Text, neueste zuerst, ohne lokal gelöschte. `filter` sucht
    /// ohne Groß-/Kleinschreibung (ASCII) in Absender, Empfänger und Betreff
    /// (Postausgang, Gesendet und Entwürfe haben das Rufzeichen im Empfänger).
    pub fn list(
        &self,
        folder: MailFolder,
        filter: &str,
        limit: usize,
    ) -> Result<Vec<MailMessage>, String> {
        let pattern = format!("%{}%", like_escape(filter.trim()));
        let sql = format!(
            "SELECT {} FROM mail_messages WHERE own_call = ?4 AND account = 'winlink' \
             AND folder = ?1 AND board = '' AND deleted = 0 \
             AND (from_addr LIKE ?2 ESCAPE '\\' OR to_addr LIKE ?2 ESCAPE '\\' OR subject LIKE ?2 ESCAPE '\\') \
             ORDER BY COALESCE(date_ms, created_ms) DESC, id DESC LIMIT ?3",
            columns(false)
        );
        let mut st = self.conn().prepare(&sql).map_err(map_err)?;
        let rows = st
            .query_map(
                params![folder.as_str(), pattern, limit as i64, self.key()],
                row_to_message,
            )
            .map_err(map_err)?;
        rows.collect::<Result<_, _>>().map_err(map_err)
    }

    /// Ungelesene im Posteingang, Zahl im Postausgang und der Entwürfe
    /// (keine Rubriken).
    pub fn counts(&self) -> Result<MailCounts, String> {
        let (inbox_unread, outbox, drafts): (i64, i64, i64) = self
            .conn()
            .query_row(
                "SELECT \
                 count(*) FILTER (WHERE folder = 'inbox' AND unread = 1 AND deleted = 0), \
                 count(*) FILTER (WHERE folder = 'outbox'), \
                 count(*) FILTER (WHERE folder = 'drafts') \
                 FROM mail_messages WHERE own_call = ?1 AND account = 'winlink'",
                [self.key()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(map_err)?;
        Ok(MailCounts {
            inbox_unread,
            outbox,
            drafts,
            boards: Vec::new(),
        })
    }

    /// Alle Nachrichten eines Ordners als gelesen; liefert die Anzahl.
    pub fn mark_all_read(&self, folder: MailFolder) -> Result<usize, String> {
        self.conn()
            .execute(
                "UPDATE mail_messages SET unread = 0 WHERE own_call = ?2 \
                 AND account = 'winlink' AND folder = ?1 AND unread = 1 AND deleted = 0",
                params![folder.as_str(), self.key()],
            )
            .map_err(map_err)
    }

    /// Entwurf anlegen (`id` = `None`) oder ändern; liefert die Kennung.
    pub fn save_draft(&self, id: Option<i64>, draft: &DraftData) -> Result<i64, String> {
        drafts::save(self.store, self.wkey()?, MailAccount::Winlink, id, draft)
    }

    /// Inhalt eines Winlink-Entwurfs dieses Rufzeichens.
    pub fn draft(&self, id: i64) -> Result<Option<DraftData>, String> {
        drafts::get(self.store, self.key(), MailAccount::Winlink, id)
    }

    /// Entwurf ganz löschen; `false`, wenn `id` keiner dieses Kontos ist.
    pub fn delete_draft(&self, id: i64) -> Result<bool, String> {
        drafts::delete(self.store, self.key(), MailAccount::Winlink, id)
    }

    /// Zeitpunkt (ms) des letzten erfolgreichen Winlink-Abgleichs.
    pub fn last_sync(&self) -> Result<Option<i64>, String> {
        let v: Option<String> = self
            .conn()
            .query_row(
                "SELECT value FROM mail_meta WHERE key = ?1",
                [winlink_sync_key(self.key())],
                |r| r.get(0),
            )
            .optional()
            .map_err(map_err)?;
        Ok(v.and_then(|v| v.parse().ok()))
    }

    pub fn set_last_sync(&self, ms: i64) -> Result<(), String> {
        let key = winlink_sync_key(self.wkey()?);
        self.conn()
            .execute(
                "INSERT INTO mail_meta (key, value) VALUES (?1, ?2) \
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                params![key, ms.to_string()],
            )
            .map_err(map_err)?;
        Ok(())
    }
}

/// Kopfzeilen einer Nachricht: alles vor der ersten Leerzeile (CRLF oder LF),
/// samt abschließendem Zeilenende; ohne Leerzeile die ganze Nachricht.
fn header_block(text: &str) -> &str {
    let end = [("\r\n\r\n", 2), ("\n\n", 1)]
        .iter()
        .filter_map(|(sep, keep)| text.find(sep).map(|i| i + keep))
        .min();
    &text[..end.unwrap_or(text.len())]
}

#[cfg(test)]
mod tests {
    use super::super::mail::{MailAccount, MailFolder, NewMail};
    use super::super::Store;

    fn received(mid: &str) -> NewMail {
        NewMail {
            folder: MailFolder::Inbox,
            board: String::new(),
            remote_id: mid.into(),
            article_no: None,
            radio_no: None,
            from_addr: "OE1ABC".into(),
            to_addr: "OE2WAO".into(),
            subject: "Winlink-Test".into(),
            date_ms: Some(1_000),
            size: 10,
            lines: 1,
            body: Some("Text".into()),
            raw_headers: "Mid: x\r\n".into(),
            unread: true,
            raw: None,
        }
    }

    #[test]
    fn winlink_insert_dedupes_mid() {
        let s = Store::open_memory().unwrap();
        let w = s.winlink_of("OE2WAO");
        let id = w
            .insert_received(&received("ABCDEF123456"), "ABCDEF123456")
            .unwrap()
            .unwrap();
        // Dieselbe Mid ein zweites Mal: nicht doppelt abgelegt.
        assert_eq!(
            w.insert_received(&received("ABCDEF123456"), "ABCDEF123456")
                .unwrap(),
            None
        );
        // Auch lokal gelöscht bleibt sie bekannt.
        s.mail_delete_local(id).unwrap();
        assert_eq!(
            w.insert_received(&received("ABCDEF123456"), "ABCDEF123456")
                .unwrap(),
            None
        );
        let m = s.mail_get(id).unwrap().unwrap();
        assert_eq!(m.account, MailAccount::Winlink);
        assert_eq!((m.folder, m.board.as_str()), (MailFolder::Inbox, ""));
        assert_eq!(m.remote_id, "ABCDEF123456");
        // Ein anderes Rufzeichen hat seinen eigenen Bestand.
        assert!(s
            .winlink_of("OE2XKL")
            .insert_received(&received("ABCDEF123456"), "ABCDEF123456")
            .unwrap()
            .is_some());
        // Bekannt ist nur der Posteingang (auch lokal gelöschte, siehe oben):
        // eine Mail an das eigene Konto mit der Mid einer gesendeten Mail
        // wird nicht abgelehnt.
        let q = w
            .queue_mime(
                "OE1ABC",
                "Raus",
                b"Mid: SENT00000001\r\n\r\nx",
                "SENT00000001",
            )
            .unwrap();
        assert!(!w.known_mids().unwrap().contains("SENT00000001"));
        w.mark_sent(q).unwrap();
        let known = w.known_mids().unwrap();
        assert!(
            known.contains("ABCDEF123456"),
            "lokal gelöscht bleibt bekannt"
        );
        assert!(!known.contains("SENT00000001"));
        assert_eq!(known.len(), 1);
        // Die eigene Mail kommt im Posteingang an.
        assert!(w
            .insert_received(&received("SENT00000001"), "SENT00000001")
            .unwrap()
            .is_some());
        assert!(w.known_mids().unwrap().contains("SENT00000001"));
        // Ohne Rufzeichen: nichts anlegen.
        assert!(s
            .winlink_of("")
            .insert_received(&received("X"), "X")
            .is_err());
    }

    #[test]
    fn winlink_delete_local_never_marks_box_delete() {
        let s = Store::open_memory().unwrap();
        let w = s.winlink_of("OE2WAO");
        let inbox = w
            .insert_received(&received("INBOX0000001"), "INBOX0000001")
            .unwrap()
            .unwrap();
        let out = w
            .queue_mime("OE1ABC", "Raus", b"x", "OUT000000001")
            .unwrap();
        let sent = w.queue_mime("OE1ABC", "Weg", b"y", "SENT00000002").unwrap();
        w.mark_sent(sent).unwrap();
        // Posteingang: nur lokal, bleibt als Marke (Mid bekannt).
        assert!(w.delete_local(inbox).unwrap());
        let m = s.mail_get(inbox).unwrap().unwrap();
        assert!(!m.delete_pending && !m.unread);
        assert!(s.mail_get_visible(inbox).unwrap().is_none());
        assert!(w.known_mids().unwrap().contains("INBOX0000001"));
        // Gesendet: nur lokal.
        assert!(w.delete_local(sent).unwrap());
        let m = s.mail_get(sent).unwrap().unwrap();
        assert!(!m.delete_pending);
        assert!(s.mail_get_visible(sent).unwrap().is_none());
        // Postausgang: ganz entfernt.
        assert!(w.delete_local(out).unwrap());
        assert!(s.mail_get(out).unwrap().is_none());
        // Zeilen eines anderen Rufzeichens oder der PR-Box bleiben.
        let other = s
            .winlink_of("OE2XKL")
            .insert_received(&received("OTHER0000001"), "OTHER0000001")
            .unwrap()
            .unwrap();
        assert!(!w.delete_local(other).unwrap());
        assert!(s.mail_get_visible(other).unwrap().is_some());
        let prbox = s.mail_of("OE2WAO").queue("OE1ABC", "PR", "z").unwrap();
        assert!(!w.delete_local(prbox).unwrap());
        assert!(s.mail_get_visible(prbox).unwrap().is_some());
    }

    #[test]
    fn winlink_mark_sent_moves_outbox_to_sent() {
        let s = Store::open_memory().unwrap();
        let w = s.winlink_of("OE2WAO");
        let raw: &[u8] = b"Mid: AAAAAAAAAAAA\r\nSubject: Hallo\r\n\r\nText \xe4\r\n";
        let a = w
            .queue_mime("OE1ABC, x@y.at", "Hallo", raw, "AAAAAAAAAAAA")
            .unwrap();
        let b = w
            .queue_mime("OE3XYZ", "Zwei", b"x", "BBBBBBBBBBBB")
            .unwrap();
        let out = w.outbox_sendable().unwrap();
        assert_eq!(out.iter().map(|m| m.id).collect::<Vec<_>>(), [a, b]);
        assert_eq!(out[0].to_addr, "OE1ABC, x@y.at");
        assert_eq!(out[0].remote_id, "AAAAAAAAAAAA");
        assert_eq!(out[0].account, MailAccount::Winlink);
        assert_eq!(s.mail_raw(a).unwrap().as_deref(), Some(raw));
        assert_eq!(w.counts().unwrap().outbox, 2);
        // Fehler setzen und löschen.
        w.set_error(b, Some("abgelehnt")).unwrap();
        assert_eq!(
            s.mail_get(b).unwrap().unwrap().error.as_deref(),
            Some("abgelehnt")
        );
        w.set_error(b, None).unwrap();
        assert_eq!(s.mail_get(b).unwrap().unwrap().error, None);
        w.set_error(a, Some("Fehler")).unwrap();
        w.mark_sent(a).unwrap();
        let m = s.mail_get(a).unwrap().unwrap();
        assert_eq!(m.folder, MailFolder::Sent);
        assert_eq!(m.error, None);
        assert!(m.date_ms.is_some());
        assert_eq!(w.outbox_sendable().unwrap().len(), 1);
        assert_eq!(w.counts().unwrap().outbox, 1);
        let sent = w.list(MailFolder::Sent, "", 50).unwrap();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].id, a);
        // Suche in Betreff/Absender.
        assert!(w.list(MailFolder::Sent, "hall", 50).unwrap().len() == 1);
        assert!(w.list(MailFolder::Sent, "zzz", 50).unwrap().is_empty());
        // Die PR-Box sieht nichts davon.
        assert!(s.mail_of("OE2WAO").outbox().unwrap().is_empty());
        assert!(s
            .mail_of("OE2WAO")
            .list(MailFolder::Sent, "", "", 50)
            .unwrap()
            .is_empty());
        // Fremde Zeile (PR-Box) wird von Winlink nicht angefasst.
        let p = s.mail_of("OE2WAO").queue("OE1ABC", "PR", "x").unwrap();
        w.mark_sent(p).unwrap();
        assert_eq!(s.mail_get(p).unwrap().unwrap().folder, MailFolder::Outbox);
    }

    #[test]
    fn winlink_counts_read_and_last_sync() {
        let s = Store::open_memory().unwrap();
        let w = s.winlink_of("OE2WAO");
        w.insert_received(&received("M1"), "M1").unwrap();
        w.insert_received(&received("M2"), "M2").unwrap();
        assert_eq!(w.counts().unwrap().inbox_unread, 2);
        assert!(w.counts().unwrap().boards.is_empty());
        assert_eq!(w.mark_all_read(MailFolder::Inbox).unwrap(), 2);
        assert_eq!(w.counts().unwrap().inbox_unread, 0);
        assert_eq!(w.last_sync().unwrap(), None);
        w.set_last_sync(42).unwrap();
        assert_eq!(w.last_sync().unwrap(), Some(42));
        // Getrennt vom Abgleich der PR-Box und anderer Rufzeichen.
        assert_eq!(s.mail_of("OE2WAO").last_sync().unwrap(), None);
        assert_eq!(s.winlink_of("OE2XKL").last_sync().unwrap(), None);
        assert!(s.winlink_of("").set_last_sync(1).is_err());
        // Löschen des Rufzeichens nimmt Winlink mit.
        assert_eq!(s.mail_delete_call("OE2WAO").unwrap(), 2);
        assert_eq!(w.last_sync().unwrap(), None);
        assert!(w.known_mids().unwrap().is_empty());
    }
}
