//! Mail-Spiegel eines eigenen Rufzeichens ([`MailScope`]): alle Abfragen
//! und Änderungen über Ordner, Rubrik oder Kennung der Box laufen nur über
//! die Zeilen dieses Rufzeichens (Spalte `own_call`). Zeilen ohne Rufzeichen
//! (`''`, vor [`Store::migrate_mail_to`]) liefert keine Abfrage. Alle
//! Abfragen gelten nur dem Konto PR-Box (`account = 'prbox'`); Winlink-Mails
//! desselben Rufzeichens verwaltet [`super::WinlinkScope`].

use std::collections::HashSet;

use rusqlite::{params, OptionalExtension};

use super::drafts::{self, DraftData};
use super::mail::MailAccount;
use super::mail::{
    call_of, columns, enc_flag, gap_add_in, last_sync_key, like_escape, line_count,
    listed_rest_matches, near_day, now_ms, radio_box_key, radio_high_key, row_to_gap,
    row_to_message, subject_lines_match, InboxRow, MailCounts, MailFolder, MailGap, MailGroup,
    MailMessage, NewMail,
};
use super::{map_err, Store};

/// Bindewert für Abfragen ohne Rufzeichen: passt auf keine Zeile.
pub(super) const NO_CALL: &str = "\u{0}";

/// Fehler beim Anlegen ohne eigenes Rufzeichen.
pub(super) const MSG_NO_CALL: &str = "Kein eigenes Rufzeichen für Mail";

/// Mail-Spiegel eines eigenen Rufzeichens (Grundrufzeichen, groß).
pub struct MailScope<'a> {
    store: &'a Store,
    call: String,
}

impl Store {
    /// Mail-Spiegel des eigenen Rufzeichens `call` (SSID und Groß/klein egal).
    pub fn mail_of(&self, call: &str) -> MailScope<'_> {
        MailScope {
            store: self,
            call: crate::own_calls::base_call(call),
        }
    }
}

impl MailScope<'_> {
    /// Grundrufzeichen dieses Spiegels (leer, wenn keins angegeben war).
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

    /// Legt eine Mail an; `None`, wenn (Ordner, Rubrik, Kennung) für dieses
    /// Rufzeichen schon vorhanden ist (auch als lokal gelöscht).
    pub fn insert(&self, m: &NewMail) -> Result<Option<i64>, String> {
        let call = self.wkey()?;
        let n = self
            .conn()
            .execute(
                "INSERT OR IGNORE INTO mail_messages (own_call, folder, board, remote_id, \
                 article_no, from_addr, to_addr, subject, date_ms, size, lines, body, \
                 raw_headers, unread, created_ms, raw_body, encrypted, radio_no) \
                 VALUES (?17, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?18)",
                params![
                    m.folder.as_str(),
                    m.board,
                    m.remote_id,
                    m.article_no,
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
                    call,
                    m.radio_no,
                ],
            )
            .map_err(map_err)?;
        Ok((n > 0).then(|| self.conn().last_insert_rowid()))
    }

    /// Liste ohne Text, neueste zuerst, ohne lokal gelöschte. `filter` sucht
    /// ohne Groß-/Kleinschreibung (ASCII) in Absender, Empfänger und Betreff
    /// (Postausgang, Gesendet und Entwürfe haben das Rufzeichen im Empfänger).
    pub fn list(
        &self,
        folder: MailFolder,
        board: &str,
        filter: &str,
        limit: usize,
    ) -> Result<Vec<MailMessage>, String> {
        let pattern = format!("%{}%", like_escape(filter.trim()));
        let sql = format!(
            "SELECT {} FROM mail_messages WHERE own_call = ?5 AND account = 'prbox' AND folder = ?1 AND board = ?2 \
             AND deleted = 0 \
             AND (from_addr LIKE ?3 ESCAPE '\\' OR to_addr LIKE ?3 ESCAPE '\\' OR subject LIKE ?3 ESCAPE '\\') \
             ORDER BY COALESCE(date_ms, created_ms) DESC, id DESC LIMIT ?4",
            columns(false)
        );
        let mut st = self.conn().prepare(&sql).map_err(map_err)?;
        let rows = st
            .query_map(
                params![folder.as_str(), board, pattern, limit as i64, self.key()],
                row_to_message,
            )
            .map_err(map_err)?;
        rows.collect::<Result<_, _>>().map_err(map_err)
    }

    /// Alle Mails eines Ordners (bzw. einer Rubrik) als gelesen; liefert die Anzahl.
    pub fn mark_all_read(&self, folder: MailFolder, board: &str) -> Result<usize, String> {
        self.conn()
            .execute(
                "UPDATE mail_messages SET unread = 0 WHERE own_call = ?3 AND account = 'prbox' AND folder = ?1 \
                 AND board = ?2 AND unread = 1 AND deleted = 0",
                params![folder.as_str(), board, self.key()],
            )
            .map_err(map_err)
    }

    /// Verteiler des jüngsten eigenen Beitrags an die Rubrik `board` (Kurzname,
    /// z. B. `OEVSV`) aus Gesendet/Postausgang; `None`, wenn es keinen gibt.
    pub fn last_dist(&self, board: &str) -> Result<Option<String>, String> {
        let board = board.trim();
        let mut st = self
            .conn()
            .prepare(
                "SELECT to_addr FROM mail_messages WHERE own_call = ?1 AND account = 'prbox' \
                 AND folder IN ('sent', 'outbox') \
                 AND deleted = 0 AND to_addr LIKE '%@%' ORDER BY created_ms DESC, id DESC \
                 LIMIT 500",
            )
            .map_err(map_err)?;
        let rows = st
            .query_map([self.key()], |r| r.get::<_, String>(0))
            .map_err(map_err)?;
        for to in rows {
            let to = to.map_err(map_err)?;
            if let Some((call, dist)) = to.split_once('@') {
                let dist = dist.trim();
                if call.trim().eq_ignore_ascii_case(board) && !dist.is_empty() {
                    return Ok(Some(dist.to_ascii_uppercase()));
                }
            }
        }
        Ok(None)
    }

    /// Persönliche Mails, die noch in der Box zu löschen sind: (id, Kennung).
    pub fn pending_deletes(&self) -> Result<Vec<(i64, String)>, String> {
        let mut st = self
            .conn()
            .prepare(
                "SELECT id, remote_id FROM mail_messages \
                 WHERE own_call = ?1 AND account = 'prbox' AND folder = 'inbox' AND delete_pending = 1 ORDER BY id",
            )
            .map_err(map_err)?;
        let rows = st
            .query_map([self.key()], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(map_err)?;
        rows.collect::<Result<_, _>>().map_err(map_err)
    }

    /// Bekannte Kennungen eines Ordners/einer Rubrik, auch lokal gelöschte.
    pub fn known_ids(&self, folder: MailFolder, board: &str) -> Result<HashSet<String>, String> {
        let mut st = self
            .conn()
            .prepare(
                "SELECT remote_id FROM mail_messages \
                 WHERE own_call = ?3 AND account = 'prbox' AND folder = ?1 AND board = ?2",
            )
            .map_err(map_err)?;
        let rows = st
            .query_map(params![folder.as_str(), board, self.key()], |r| {
                r.get::<_, String>(0)
            })
            .map_err(map_err)?;
        rows.collect::<Result<_, _>>().map_err(map_err)
    }

    /// Setzt `gone` für alle Mails des Ordners (ohne Rubrik): gesetzt, wenn die
    /// Kennung nicht in `present` steht, sonst zurückgesetzt.
    pub fn set_gone(&self, folder: MailFolder, present: &HashSet<String>) -> Result<(), String> {
        let tx = self.store.write_tx()?;
        let rows: Vec<(i64, String, bool)> = {
            let mut st = tx
                .prepare(
                    "SELECT id, remote_id, gone FROM mail_messages \
                     WHERE own_call = ?2 AND account = 'prbox' AND folder = ?1 AND board = ''",
                )
                .map_err(map_err)?;
            let it = st
                .query_map(params![folder.as_str(), self.key()], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? != 0))
                })
                .map_err(map_err)?;
            it.collect::<Result<_, _>>().map_err(map_err)?
        };
        for (id, rid, was_gone) in rows {
            let gone = !present.contains(&rid);
            if gone != was_gone {
                tx.execute(
                    "UPDATE mail_messages SET gone = ?2 WHERE id = ?1",
                    params![id, gone],
                )
                .map_err(map_err)?;
            }
        }
        tx.commit().map_err(map_err)
    }

    /// Neue Mail im Postausgang; liefert die Zeilennummer.
    pub fn queue(&self, to: &str, subject: &str, body: &str) -> Result<i64, String> {
        let call = self.wkey()?;
        let now = now_ms();
        self.conn()
            .execute(
                "INSERT INTO mail_messages (own_call, folder, board, remote_id, to_addr, subject, \
                 date_ms, size, lines, body, created_ms) VALUES (?7, 'outbox', '', \
                 'local-' || lower(hex(randomblob(8))), ?1, ?2, ?3, ?4, ?5, ?6, ?3)",
                params![
                    to,
                    subject,
                    now,
                    body.len() as i64,
                    line_count(body),
                    body,
                    call
                ],
            )
            .map_err(map_err)?;
        Ok(self.conn().last_insert_rowid())
    }

    /// Neue Mail mit Anhang (MIME) im Postausgang: `body` ist die ganze
    /// MIME-Mail, `headers` ihre Kopfzeilen (MIME-Version, Content-Type).
    /// Liste, Leser und Versand nutzen beides wie bei empfangenen Mails.
    pub fn queue_mime(
        &self,
        to: &str,
        subject: &str,
        body: &str,
        headers: &str,
    ) -> Result<i64, String> {
        let tx = self.store.write_tx()?;
        let id = self.queue(to, subject, body)?;
        self.conn()
            .execute(
                "UPDATE mail_messages SET raw_headers = ?2 WHERE id = ?1",
                params![id, headers],
            )
            .map_err(map_err)?;
        tx.commit().map_err(map_err)?;
        Ok(id)
    }

    /// Postausgang-Mail mit Rohtext; `body` (TEXT) ist nur die Vorschau
    /// (Latin-1-Abbild der Bytes wird NICHT gespeichert). Gesendet werden
    /// die Rohbytes unverändert; `size` ist ihre Länge.
    pub fn queue_raw(
        &self,
        to: &str,
        subject: &str,
        preview: &str,
        raw: &[u8],
    ) -> Result<i64, String> {
        let call = self.wkey()?;
        let now = now_ms();
        let lines = raw.split(|&b| b == b'\n').filter(|l| !l.is_empty()).count() as i64;
        self.conn()
            .execute(
                "INSERT INTO mail_messages (own_call, folder, board, remote_id, to_addr, subject, \
                 date_ms, size, lines, body, created_ms, raw_body) VALUES (?8, 'outbox', '', \
                 'local-' || lower(hex(randomblob(8))), ?1, ?2, ?3, ?4, ?5, ?6, ?3, ?7)",
                params![
                    to,
                    subject,
                    now,
                    raw.len() as i64,
                    lines,
                    preview,
                    raw,
                    call
                ],
            )
            .map_err(map_err)?;
        Ok(self.conn().last_insert_rowid())
    }

    /// Verschlüsselte Mail in den Postausgang: `subject`/`plain` sind der
    /// eigene Klartext (nur lokal; gesendet wird der Betreff
    /// [`crate::mail::crypt::OUTER_SUBJECT`]), `envelope` die fertige Mail
    /// (Kopfzeilen und Rüstung, im Zeichensatz der Box), die unverändert
    /// gesendet und auch bei einem erneuten Versand nie neu verschlüsselt wird.
    pub fn queue_encrypted(
        &self,
        to: &str,
        subject: &str,
        plain: &str,
        envelope: &[u8],
    ) -> Result<i64, String> {
        let tx = self.store.write_tx()?;
        let id = self.queue_raw(to, subject, plain, envelope)?;
        self.conn()
            .execute("UPDATE mail_messages SET encrypted = 1 WHERE id = ?1", [id])
            .map_err(map_err)?;
        tx.commit().map_err(map_err)?;
        Ok(id)
    }

    /// Ganzer Satz Rohtext-Mails (Betreff, Vorschau, Rohbytes) in einer
    /// Transaktion: bei einem Fehler bleibt keine Mail des Satzes liegen.
    pub fn queue_raw_set(
        &self,
        to: &str,
        parts: &[(&str, &str, &[u8])],
    ) -> Result<Vec<i64>, String> {
        let tx = self.store.write_tx()?;
        let mut ids = Vec::with_capacity(parts.len());
        for (subject, preview, raw) in parts {
            ids.push(self.queue_raw(to, subject, preview, raw)?);
        }
        tx.commit().map_err(map_err)?;
        Ok(ids)
    }

    /// Alle Mails im Postausgang samt Text, älteste zuerst.
    pub fn outbox(&self) -> Result<Vec<MailMessage>, String> {
        let sql = format!(
            "SELECT {} FROM mail_messages WHERE own_call = ?1 AND account = 'prbox' AND folder = 'outbox' ORDER BY id",
            columns(true)
        );
        let mut st = self.conn().prepare(&sql).map_err(map_err)?;
        let rows = st
            .query_map([self.key()], row_to_message)
            .map_err(map_err)?;
        rows.collect::<Result<_, _>>().map_err(map_err)
    }

    /// Mails im Postausgang, die der automatische Versand senden darf
    /// (ohne die wegen unklarer Zustellung angehaltenen).
    pub fn outbox_sendable(&self) -> Result<Vec<MailMessage>, String> {
        Ok(self.outbox()?.into_iter().filter(|m| !m.held).collect())
    }

    /// Zeitpunkt (ms) des letzten erfolgreichen Abgleichs, falls bekannt.
    pub fn last_sync(&self) -> Result<Option<i64>, String> {
        let v: Option<String> = self
            .conn()
            .query_row(
                "SELECT value FROM mail_meta WHERE key = ?1",
                [last_sync_key(self.key())],
                |r| r.get(0),
            )
            .optional()
            .map_err(map_err)?;
        Ok(v.and_then(|v| v.parse().ok()))
    }

    pub fn set_last_sync(&self, ms: i64) -> Result<(), String> {
        let key = last_sync_key(self.wkey()?);
        self.conn()
            .execute(
                "INSERT INTO mail_meta (key, value) VALUES (?1, ?2) \
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                params![key, ms.to_string()],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Kennung der MBL-Box, zu der die Funk-Nummern gehören.
    pub fn radio_box(&self) -> Result<Option<String>, String> {
        self.meta_get(&radio_box_key(self.key()))
    }

    pub fn set_radio_box(&self, id: &str) -> Result<(), String> {
        self.meta_set(&radio_box_key(self.wkey()?), id)
    }

    /// Höchste gesehene Funk-Nummer.
    pub fn radio_high(&self) -> Result<Option<i64>, String> {
        Ok(self
            .meta_get(&radio_high_key(self.key()))?
            .and_then(|v| v.parse().ok()))
    }

    /// Merkt den Höchststand; kleinere Werte als der gespeicherte zählen nicht.
    pub fn set_radio_high(&self, n: i64) -> Result<(), String> {
        let key = radio_high_key(self.wkey()?);
        if self.radio_high()?.is_some_and(|h| h >= n) {
            return Ok(());
        }
        self.meta_set(&key, &n.to_string())
    }

    /// Alle Funk-Nummern dieses Rufzeichens vergessen und den Höchststand
    /// löschen (die Box-Kennung bleibt; der Aufrufer setzt gleich die neue).
    pub fn reset_radio(&self) -> Result<(), String> {
        let call = self.wkey()?;
        self.conn()
            .execute(
                "UPDATE mail_messages SET radio_no = NULL \
                 WHERE own_call = ?1 AND account = 'prbox' AND radio_no IS NOT NULL",
                [call],
            )
            .map_err(map_err)?;
        self.conn()
            .execute(
                "DELETE FROM mail_meta WHERE key = ?1",
                [radio_high_key(call)],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Zeile dieses Rufzeichens mit dieser Funk-Nummer: nicht gelöschte und
    /// solche, deren Löschen in der Box noch aussteht (fertig gelöschte nie).
    /// Mehrere Treffer sind ein Fehler.
    pub fn find_radio_no(&self, n: i64) -> Result<Option<MailMessage>, String> {
        let sql = format!(
            "SELECT {} FROM mail_messages WHERE own_call = ?1 AND account = 'prbox' AND radio_no = ?2 \
             AND (deleted = 0 OR delete_pending = 1) ORDER BY id LIMIT 2",
            columns(false)
        );
        let mut st = self.conn().prepare(&sql).map_err(map_err)?;
        let rows = st
            .query_map(params![self.key(), n], row_to_message)
            .map_err(map_err)?;
        let mut found: Vec<MailMessage> = rows.collect::<Result<_, _>>().map_err(map_err)?;
        if found.len() > 1 {
            return Err(format!("Funk-Nummer {n} mehrfach vergeben"));
        }
        Ok(found.pop())
    }

    fn meta_get(&self, key: &str) -> Result<Option<String>, String> {
        self.conn()
            .query_row("SELECT value FROM mail_meta WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()
            .map_err(map_err)
    }

    fn meta_set(&self, key: &str, value: &str) -> Result<(), String> {
        self.conn()
            .execute(
                "INSERT INTO mail_meta (key, value) VALUES (?1, ?2) \
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )
            .map_err(map_err)?;
        Ok(())
    }

    pub fn counts(&self) -> Result<MailCounts, String> {
        let inbox_unread: i64 = self
            .conn()
            .query_row(
                "SELECT count(*) FROM mail_messages \
                 WHERE own_call = ?1 AND account = 'prbox' AND folder = 'inbox' AND unread = 1 AND deleted = 0",
                [self.key()],
                |r| r.get(0),
            )
            .map_err(map_err)?;
        let outbox: i64 = self
            .conn()
            .query_row(
                "SELECT count(*) FROM mail_messages WHERE own_call = ?1 AND account = 'prbox' AND folder = 'outbox'",
                [self.key()],
                |r| r.get(0),
            )
            .map_err(map_err)?;
        let drafts: i64 = self
            .conn()
            .query_row(
                "SELECT count(*) FROM mail_messages WHERE own_call = ?1 AND account = 'prbox' AND folder = 'drafts'",
                [self.key()],
                |r| r.get(0),
            )
            .map_err(map_err)?;
        let boards = self
            .groups()?
            .into_iter()
            .filter(|g| g.subscribed)
            .map(|g| (g.name, g.unread))
            .collect();
        Ok(MailCounts {
            inbox_unread,
            outbox,
            drafts,
            boards,
        })
    }

    /// Entwurf anlegen (`id` = `None`) oder ändern; liefert die Kennung.
    pub fn save_draft(&self, id: Option<i64>, draft: &DraftData) -> Result<i64, String> {
        drafts::save(self.store, self.wkey()?, MailAccount::PrBox, id, draft)
    }

    /// Inhalt eines PR-Box-Entwurfs dieses Rufzeichens.
    pub fn draft(&self, id: i64) -> Result<Option<DraftData>, String> {
        drafts::get(self.store, self.key(), MailAccount::PrBox, id)
    }

    /// Entwurf ganz löschen; `false`, wenn `id` keiner dieses Kontos ist.
    pub fn delete_draft(&self, id: i64) -> Result<bool, String> {
        drafts::delete(self.store, self.key(), MailAccount::PrBox, id)
    }

    /// Hat der Posteingang noch nie eine Mail gehabt (auch keine gelöschte)?
    /// Dann gilt beim Abgleich die 14-Tage-Regel.
    pub fn inbox_empty(&self) -> Result<bool, String> {
        let n: i64 = self
            .conn()
            .query_row(
                "SELECT count(*) FROM mail_messages WHERE own_call = ?1 AND account = 'prbox' AND folder = 'inbox'",
                [self.key()],
                |r| r.get(0),
            )
            .map_err(map_err)?;
        Ok(n == 0)
    }

    /// Alle bekannten Rubriken, nach Name.
    pub fn groups(&self) -> Result<Vec<MailGroup>, String> {
        let mut st = self
            .conn()
            .prepare(
                "SELECT g.name, g.subscribed, g.since_ms, g.max_age_days, g.last_article, \
                 g.article_count, (SELECT count(*) FROM mail_messages m \
                 WHERE m.own_call = g.own_call AND m.account = 'prbox' AND m.folder = 'board' \
                 AND m.board = g.name AND m.unread = 1 AND m.deleted = 0) \
                 FROM mail_groups g WHERE g.own_call = ?1 ORDER BY g.name",
            )
            .map_err(map_err)?;
        let rows = st
            .query_map([self.key()], |r| {
                Ok(MailGroup {
                    name: r.get(0)?,
                    subscribed: r.get::<_, i64>(1)? != 0,
                    since_ms: r.get(2)?,
                    max_age_days: r.get::<_, i64>(3)?.clamp(0, u32::MAX as i64) as u32,
                    last_article: r.get(4)?,
                    article_count: r.get(5)?,
                    unread: r.get(6)?,
                })
            })
            .map_err(map_err)?;
        rows.collect::<Result<_, _>>().map_err(map_err)
    }

    /// Aus `LIST`: legt die Rubrik an (nicht abonniert) oder aktualisiert die Anzahl.
    pub fn group_upsert_listed(&self, name: &str, count: i64) -> Result<(), String> {
        let call = self.wkey()?;
        self.conn()
            .execute(
                "INSERT INTO mail_groups (own_call, name, article_count) VALUES (?3, ?1, ?2) \
                 ON CONFLICT(own_call, name) DO UPDATE SET article_count = excluded.article_count",
                params![name, count, call],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Abonnieren/Abbestellen. Beim neuen Abonnieren wird `since_ms` auf
    /// `now_ms` gesetzt; `last_article` bleibt erhalten.
    pub fn subscribe(
        &self,
        name: &str,
        subscribed: bool,
        max_age_days: u32,
        now_ms: i64,
    ) -> Result<(), String> {
        let call = self.wkey()?;
        self.conn()
            .execute(
                "INSERT INTO mail_groups (own_call, name, subscribed, since_ms, max_age_days) \
                 VALUES (?5, ?1, ?2, ?3, ?4) \
                 ON CONFLICT(own_call, name) DO UPDATE SET \
                 since_ms = CASE WHEN excluded.subscribed = 1 AND subscribed = 0 \
                     THEN excluded.since_ms ELSE since_ms END, \
                 subscribed = excluded.subscribed, max_age_days = excluded.max_age_days",
                params![name, subscribed, now_ms, max_age_days, call],
            )
            .map_err(map_err)?;
        Ok(())
    }

    pub fn group_set_last(&self, name: &str, last_article: i64) -> Result<(), String> {
        self.conn()
            .execute(
                "UPDATE mail_groups SET last_article = ?2 WHERE own_call = ?3 AND name = ?1",
                params![name, last_article, self.key()],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Kleinste gespeicherte Artikelnummer einer Rubrik (auch lokal gelöschte),
    /// für „Ältere laden“.
    pub fn board_oldest_article(&self, board: &str) -> Result<Option<i64>, String> {
        self.conn()
            .query_row(
                "SELECT min(article_no) FROM mail_messages \
                 WHERE own_call = ?2 AND account = 'prbox' AND folder = 'board' AND board = ?1",
                params![board, self.key()],
                |r| r.get(0),
            )
            .map_err(map_err)
    }

    /// Vorgemerkte Mails ohne Text (nicht lokal gelöscht), älteste zuerst.
    pub fn fetch_pending(&self) -> Result<Vec<MailMessage>, String> {
        let sql = format!(
            "SELECT {} FROM mail_messages WHERE own_call = ?1 AND account = 'prbox' AND fetch_pending = 1 \
             AND body IS NULL AND deleted = 0 ORDER BY id",
            columns(false)
        );
        let mut st = self.conn().prepare(&sql).map_err(map_err)?;
        let rows = st
            .query_map([self.key()], row_to_message)
            .map_err(map_err)?;
        rows.collect::<Result<_, _>>().map_err(map_err)
    }

    /// Lücke `lo..=hi` der Rubrik merken; überlappende und angrenzende
    /// Lücken werden verschmolzen (`want` = größter Wert).
    pub fn gap_add(&self, board: &str, lo: i64, hi: i64) -> Result<(), String> {
        let call = self.wkey()?;
        let tx = self.store.write_tx()?;
        gap_add_in(&tx, call, board, lo, hi, 0)?;
        tx.commit().map_err(map_err)
    }

    /// Lücken einer Rubrik, aufsteigend.
    pub fn gaps(&self, board: &str) -> Result<Vec<MailGap>, String> {
        let mut st = self
            .conn()
            .prepare(
                "SELECT board, lo, hi, want FROM mail_gaps \
                 WHERE own_call = ?2 AND board = ?1 ORDER BY lo",
            )
            .map_err(map_err)?;
        let rows = st
            .query_map(params![board, self.key()], row_to_gap)
            .map_err(map_err)?;
        rows.collect::<Result<_, _>>().map_err(map_err)
    }

    /// Alle Lücken mit `want > 0` (zum Holen vorgemerkt).
    pub fn gaps_wanted(&self) -> Result<Vec<MailGap>, String> {
        let mut st = self
            .conn()
            .prepare(
                "SELECT board, lo, hi, want FROM mail_gaps \
                 WHERE own_call = ?1 AND want > 0 ORDER BY board, lo",
            )
            .map_err(map_err)?;
        let rows = st.query_map([self.key()], row_to_gap).map_err(map_err)?;
        rows.collect::<Result<_, _>>().map_err(map_err)
    }

    pub fn gap_want(&self, board: &str, lo: i64, want: u8) -> Result<(), String> {
        self.conn()
            .execute(
                "UPDATE mail_gaps SET want = ?3 WHERE own_call = ?4 AND board = ?1 AND lo = ?2",
                params![board, lo, want, self.key()],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Entfernt `lo..=hi` aus allen Lücken der Rubrik; eine umschließende
    /// Lücke wird geteilt.
    pub fn gap_fill(&self, board: &str, lo: i64, hi: i64) -> Result<(), String> {
        let call = self.key();
        let tx = self.store.write_tx()?;
        let hit: Vec<MailGap> = {
            let mut st = tx
                .prepare(
                    "SELECT board, lo, hi, want FROM mail_gaps \
                     WHERE own_call = ?4 AND board = ?1 AND lo <= ?3 AND hi >= ?2",
                )
                .map_err(map_err)?;
            let rows = st
                .query_map(params![board, lo, hi, call], row_to_gap)
                .map_err(map_err)?;
            rows.collect::<Result<_, _>>().map_err(map_err)?
        };
        for g in hit {
            tx.execute(
                "DELETE FROM mail_gaps WHERE own_call = ?3 AND board = ?1 AND lo = ?2",
                params![board, g.lo, call],
            )
            .map_err(map_err)?;
            for (l, h) in [(g.lo, lo - 1), (hi + 1, g.hi)] {
                if l <= h {
                    tx.execute(
                        "INSERT INTO mail_gaps (own_call, board, lo, hi, want) \
                         VALUES (?5, ?1, ?2, ?3, ?4)",
                        params![board, l, h, g.want, call],
                    )
                    .map_err(map_err)?;
                }
            }
        }
        tx.commit().map_err(map_err)
    }

    /// Alle Lücken einer Rubrik verwerfen (z. B. nach einer Umnummerierung).
    pub fn gaps_clear(&self, board: &str) -> Result<(), String> {
        self.conn()
            .execute(
                "DELETE FROM mail_gaps WHERE own_call = ?2 AND board = ?1",
                params![board, self.key()],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Größte Artikelnummer der Rubrik (auch lokal gelöschte).
    pub fn max_article(&self, folder: MailFolder, board: &str) -> Result<Option<i64>, String> {
        self.conn()
            .query_row(
                "SELECT max(article_no) FROM mail_messages \
                 WHERE own_call = ?3 AND account = 'prbox' AND folder = ?1 AND board = ?2",
                params![folder.as_str(), board, self.key()],
                |r| r.get(0),
            )
            .map_err(map_err)
    }

    /// Sucht die Mail zu einer Zeile der Box-Liste: Absender (ohne `@…`),
    /// Datum (UTC), Zeit (falls bekannt), Betreff beginnt mit dem (evtl.
    /// gekürzten) Listentitel, Zeilenzahl ±1.
    #[allow(clippy::too_many_arguments)]
    pub fn find_listed(
        &self,
        folder: MailFolder,
        board: &str,
        from: &str,
        day: (u32, u32, u32),
        time: Option<(u32, u32)>,
        subject_prefix: &str,
        lines: u32,
    ) -> Result<Option<i64>, String> {
        let want_call = call_of(from);
        let prefix = subject_prefix.trim_end();
        let mut st = self
            .conn()
            .prepare(
                "SELECT id, from_addr, subject, date_ms, lines FROM mail_messages \
                 WHERE own_call = ?3 AND account = 'prbox' AND folder = ?1 AND board = ?2 AND date_ms IS NOT NULL \
                 ORDER BY id",
            )
            .map_err(map_err)?;
        let rows = st
            .query_map(params![folder.as_str(), board, self.key()], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            })
            .map_err(map_err)?;
        for row in rows {
            let (id, f, subj, ms, n) = row.map_err(map_err)?;
            if call_of(&f) == want_call
                && listed_rest_matches(&subj, Some(ms), n, day, time, prefix, lines)
            {
                return Ok(Some(id));
            }
        }
        Ok(None)
    }

    /// Funk-Titel im Posteingang (Ersatzkennung `CALL#n`, ohne Text), deren
    /// Mail es schon gibt (z. B. über POP3, die Liste ordnete sie nicht zu):
    /// Die Mail erhält die Box-Nummer, der leere Titel verschwindet. Lokal,
    /// ohne Funk; liefert die Zahl der entfernten Titel.
    pub fn merge_inbox_titles(&self) -> Result<usize, String> {
        use chrono::{Datelike, Timelike};
        let all = self.inbox_rows()?;
        let is_title = |m: &InboxRow| {
            !m.has_body
                && m.remote_id
                    .rsplit_once('#')
                    .is_some_and(|(c, n)| !c.is_empty() && n.parse::<i64>().is_ok())
        };
        let mut used = HashSet::new();
        let mut merged = 0;
        for t in all
            .iter()
            .filter(|m| is_title(m) && !m.deleted && !m.delete_pending)
        {
            let (Some(n), Some(dt)) = (
                t.article_no,
                t.date_ms.and_then(chrono::DateTime::from_timestamp_millis),
            ) else {
                continue;
            };
            let dt = dt.naive_utc();
            let day = (dt.day(), dt.month(), dt.year() as u32);
            let time = Some((dt.hour(), dt.minute())).filter(|&x| x != (0, 0));
            let listed = u32::try_from(t.lines).unwrap_or(0);
            let free = |m: &InboxRow| {
                // Fertig gelöschte nicht: die Box hat sie gelöscht, ein
                // gleich aussehender Titel ist eine andere Mail.
                !is_title(m)
                    && m.has_body
                    && (!m.deleted || m.delete_pending)
                    && !used.contains(&m.id)
                    && m.article_no.is_none_or(|a| a == n)
                    && call_of(&m.from_addr) == call_of(&t.from_addr)
            };
            let strict = all.iter().find(|m| {
                free(m)
                    && listed_rest_matches(
                        &m.subject, m.date_ms, m.lines, day, time, &t.subject, listed,
                    )
            });
            // Weitergeleitete Mail: Die Liste zeigt den Eingang in der Box, der
            // Mailkopf das Absendedatum (eigener Bestand: 2 Tage). Nur hier,
            // bei einem leeren Titel und genau einer passenden Mail: Beim
            // Einlesen neuer Mails könnte die lockere Regel eine neue Mail
            // einer alten gleichen Betreffs zuordnen.
            let loose: Vec<&InboxRow> = all
                .iter()
                .filter(|m| {
                    free(m)
                        // Absendedatum nie nach dem Eingang in der Box.
                        && m.date_ms.is_some_and(|ms| near_day(ms, day) && ms <= t.date_ms.unwrap_or(i64::MAX) + 120_000)
                        && subject_lines_match(&m.subject, m.lines, &t.subject, listed)
                })
                .collect();
            let hit = strict.or(match loose[..] {
                [one] => Some(one),
                _ => None,
            });
            let Some(m) = hit else { continue };
            used.insert(m.id);
            let tx = self.store.write_tx()?;
            tx.execute(
                "UPDATE mail_messages SET article_no = ?2 WHERE id = ?1",
                params![m.id, n],
            )
            .map_err(map_err)?;
            tx.execute("DELETE FROM mail_messages WHERE id = ?1", [t.id])
                .map_err(map_err)?;
            if t.fetch_pending {
                // Vom Nutzer angefordert (die Oberfläche zeigt gerade den
                // Titel): die Mail übernimmt seine Zeilennummer.
                tx.execute(
                    "UPDATE mail_messages SET id = ?1 WHERE id = ?2",
                    params![t.id, m.id],
                )
                .map_err(map_err)?;
            }
            tx.commit().map_err(map_err)?;
            merged += 1;
        }
        if merged > 0 {
            tracing::info!(
                merged,
                call = %self.call,
                "Posteingang: leere Funk-Titel mit vorhandenen Mails zusammengeführt"
            );
        }
        Ok(merged)
    }

    /// Alle Zeilen des Posteingangs (auch gelöschte), ohne Text.
    fn inbox_rows(&self) -> Result<Vec<InboxRow>, String> {
        let mut st = self
            .conn()
            .prepare(
                "SELECT id, remote_id, article_no, from_addr, subject, date_ms, lines, \
                 body IS NOT NULL, deleted, delete_pending, fetch_pending FROM mail_messages \
                 WHERE own_call = ?1 AND account = 'prbox' AND folder = 'inbox' AND board = '' ORDER BY id",
            )
            .map_err(map_err)?;
        let rows = st
            .query_map([self.key()], |r| {
                Ok(InboxRow {
                    id: r.get(0)?,
                    remote_id: r.get(1)?,
                    article_no: r.get(2)?,
                    from_addr: r.get(3)?,
                    subject: r.get(4)?,
                    date_ms: r.get(5)?,
                    lines: r.get(6)?,
                    has_body: r.get(7)?,
                    deleted: r.get(8)?,
                    delete_pending: r.get(9)?,
                    fetch_pending: r.get(10)?,
                })
            })
            .map_err(map_err)?;
        rows.collect::<Result<_, _>>().map_err(map_err)
    }

    /// Zeile mit dieser Kennung im Ordner/der Rubrik (auch lokal gelöscht).
    pub fn find_rid(
        &self,
        folder: MailFolder,
        board: &str,
        rid: &str,
    ) -> Result<Option<i64>, String> {
        self.conn()
            .query_row(
                "SELECT id FROM mail_messages \
                 WHERE own_call = ?4 AND account = 'prbox' AND folder = ?1 AND board = ?2 AND remote_id = ?3",
                params![folder.as_str(), board, rid, self.key()],
                |r| r.get(0),
            )
            .optional()
            .map_err(map_err)
    }

    /// Zeile mit dieser Box-Nummer im Ordner/der Rubrik (auch lokal gelöscht).
    pub fn find_article(
        &self,
        folder: MailFolder,
        board: &str,
        n: i64,
    ) -> Result<Option<i64>, String> {
        self.conn()
            .query_row(
                "SELECT id FROM mail_messages \
                 WHERE own_call = ?4 AND account = 'prbox' AND folder = ?1 AND board = ?2 AND article_no = ?3 \
                 ORDER BY id LIMIT 1",
                params![folder.as_str(), board, n, self.key()],
                |r| r.get(0),
            )
            .optional()
            .map_err(map_err)
    }

    /// Einträge ohne Text eines Ordners/einer Rubrik, älteste zuerst: nicht
    /// gelöschte und solche, deren Löschen in der Box noch aussteht (sie
    /// brauchen die Kennung der Box dafür). Fertig gelöschte nie.
    pub fn title_rows(&self, folder: MailFolder, board: &str) -> Result<Vec<MailMessage>, String> {
        let sql = format!(
            "SELECT {} FROM mail_messages WHERE own_call = ?3 AND account = 'prbox' AND folder = ?1 AND board = ?2 \
             AND body IS NULL AND (deleted = 0 OR delete_pending = 1) ORDER BY id",
            columns(false)
        );
        let mut st = self.conn().prepare(&sql).map_err(map_err)?;
        let rows = st
            .query_map(params![folder.as_str(), board, self.key()], row_to_message)
            .map_err(map_err)?;
        rows.collect::<Result<_, _>>().map_err(map_err)
    }

    /// Zeilen mit Kennung `board#…` (Ersatzkennung über Funk), älteste
    /// zuerst; wie [`MailScope::title_rows`] nie fertig gelöschte.
    pub fn fallback_rows(
        &self,
        folder: MailFolder,
        board: &str,
    ) -> Result<Vec<MailMessage>, String> {
        let sql = format!(
            "SELECT {} FROM mail_messages WHERE own_call = ?4 AND account = 'prbox' AND folder = ?1 AND board = ?2 \
             AND remote_id LIKE ?3 ESCAPE '\\' AND (deleted = 0 OR delete_pending = 1) \
             ORDER BY id",
            columns(false)
        );
        let pattern = format!("{}#%", like_escape(board));
        let mut st = self.conn().prepare(&sql).map_err(map_err)?;
        let rows = st
            .query_map(
                params![folder.as_str(), board, pattern, self.key()],
                row_to_message,
            )
            .map_err(map_err)?;
        rows.collect::<Result<_, _>>().map_err(map_err)
    }

    /// Box hat umnummeriert (Funk-Weg): alle Nummern des Ordners/der Rubrik
    /// vergessen und die Zuordnung `map` (Zeile, neue Nummer) übernehmen.
    /// Ersatzkennungen `scope#<n>` beziehen sich auf die alten Nummern:
    /// zugeordnete Zeilen erhalten `scope#<neu>`, die übrigen
    /// `scope#<alt>~<id>` (so stoßen neue Titel unter ihrer Nummer nicht auf
    /// eine alte Kennung). Alles in einer Transaktion.
    pub fn renumber(
        &self,
        folder: MailFolder,
        board: &str,
        scope: &str,
        map: &[(i64, i64)],
    ) -> Result<(), String> {
        let is_fallback = |rid: &str| {
            rid.strip_prefix(scope)
                .and_then(|r| r.strip_prefix('#'))
                .is_some_and(|n| n.parse::<i64>().is_ok())
        };
        let call = self.key();
        let tx = self.store.write_tx()?;
        let rows: Vec<(i64, String)> = {
            let mut st = tx
                .prepare(
                    "SELECT id, remote_id FROM mail_messages \
                     WHERE own_call = ?3 AND account = 'prbox' AND folder = ?1 AND board = ?2",
                )
                .map_err(map_err)?;
            let rows = st
                .query_map(params![folder.as_str(), board, call], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .map_err(map_err)?;
            rows.collect::<Result<_, _>>().map_err(map_err)?
        };
        tx.execute(
            "UPDATE mail_messages SET article_no = NULL \
             WHERE own_call = ?3 AND account = 'prbox' AND folder = ?1 AND board = ?2",
            params![folder.as_str(), board, call],
        )
        .map_err(map_err)?;
        let ids: HashSet<i64> = rows.iter().map(|(id, _)| *id).collect();
        let mut fallback = HashSet::new();
        for (id, rid) in &rows {
            if is_fallback(rid) {
                fallback.insert(*id);
                tx.execute(
                    "UPDATE mail_messages SET remote_id = ?2 WHERE id = ?1",
                    params![id, format!("{rid}~{id}")],
                )
                .map_err(map_err)?;
            }
        }
        for &(id, n) in map {
            if !ids.contains(&id) {
                // Zeile eines anderen Rufzeichens/Ordners: nie anfassen.
                continue;
            }
            if fallback.contains(&id) {
                tx.execute(
                    "UPDATE mail_messages SET article_no = ?2, remote_id = ?3 WHERE id = ?1",
                    params![id, n, format!("{scope}#{n}")],
                )
            } else {
                tx.execute(
                    "UPDATE mail_messages SET article_no = ?2 WHERE id = ?1",
                    params![id, n],
                )
            }
            .map_err(map_err)?;
        }
        tx.commit().map_err(map_err)
    }

    /// Rubrik umbenennen (Gruppe, Mails, Lücken). Gibt es `new` schon, wird
    /// zusammengeführt: Abo, wenn eine der beiden abonniert ist; letzter
    /// Artikel = Maximum; Alter des Ziels. Doppelte Mails der alten Rubrik
    /// werden verworfen.
    pub fn group_rename(&self, old: &str, new: &str) -> Result<(), String> {
        if old == new {
            return Ok(());
        }
        let call = self.key();
        let tx = self.store.write_tx()?;
        tx.execute(
            "DELETE FROM mail_messages WHERE own_call = ?3 AND account = 'prbox' AND board = ?1 \
             AND EXISTS (SELECT 1 FROM mail_messages n \
             WHERE n.own_call = mail_messages.own_call AND n.account = mail_messages.account AND n.board = ?2 \
             AND n.folder = mail_messages.folder AND n.remote_id = mail_messages.remote_id)",
            params![old, new, call],
        )
        .map_err(map_err)?;
        tx.execute(
            "UPDATE mail_messages SET board = ?2 WHERE own_call = ?3 AND account = 'prbox' AND board = ?1",
            params![old, new, call],
        )
        .map_err(map_err)?;
        let exists = |name: &str| -> Result<bool, String> {
            Ok(tx
                .query_row(
                    "SELECT 1 FROM mail_groups WHERE own_call = ?2 AND name = ?1",
                    params![name, call],
                    |_| Ok(()),
                )
                .optional()
                .map_err(map_err)?
                .is_some())
        };
        let target = exists(new)?;
        let old_row = exists(old)?;
        if target && old_row {
            tx.execute(
                "UPDATE mail_groups SET \
                 since_ms = CASE WHEN subscribed = 0 AND (SELECT subscribed FROM mail_groups \
                     WHERE own_call = ?3 AND name = ?1) = 1 THEN (SELECT since_ms FROM mail_groups \
                     WHERE own_call = ?3 AND name = ?1) ELSE since_ms END, \
                 subscribed = MAX(subscribed, (SELECT subscribed FROM mail_groups \
                     WHERE own_call = ?3 AND name = ?1)), \
                 last_article = MAX(last_article, (SELECT last_article FROM mail_groups \
                     WHERE own_call = ?3 AND name = ?1)), \
                 article_count = MAX(article_count, (SELECT article_count FROM mail_groups \
                     WHERE own_call = ?3 AND name = ?1)) \
                 WHERE own_call = ?3 AND name = ?2",
                params![old, new, call],
            )
            .map_err(map_err)?;
            tx.execute(
                "DELETE FROM mail_groups WHERE own_call = ?2 AND name = ?1",
                params![old, call],
            )
            .map_err(map_err)?;
        } else {
            tx.execute(
                "UPDATE mail_groups SET name = ?2 WHERE own_call = ?3 AND name = ?1",
                params![old, new, call],
            )
            .map_err(map_err)?;
        }
        let gaps: Vec<MailGap> = {
            let mut st = tx
                .prepare(
                    "SELECT board, lo, hi, want FROM mail_gaps WHERE own_call = ?2 AND board = ?1",
                )
                .map_err(map_err)?;
            let rows = st
                .query_map(params![old, call], row_to_gap)
                .map_err(map_err)?;
            rows.collect::<Result<_, _>>().map_err(map_err)?
        };
        tx.execute(
            "DELETE FROM mail_gaps WHERE own_call = ?2 AND board = ?1",
            params![old, call],
        )
        .map_err(map_err)?;
        for g in gaps {
            gap_add_in(&tx, call, new, g.lo, g.hi, g.want)?;
        }
        tx.commit().map_err(map_err)
    }
}

#[cfg(test)]
mod tests {
    use super::super::mail::{MailFolder, NewMail};
    use super::super::Store;
    use rusqlite::Connection;

    fn new(folder: MailFolder, board: &str, rid: &str) -> NewMail {
        NewMail {
            folder,
            board: board.into(),
            remote_id: rid.into(),
            article_no: None,
            radio_no: None,
            from_addr: "OE2XZR@OE2XZR.AUT.EU".into(),
            to_addr: "OE2WAO".into(),
            subject: "Hallo Welt".into(),
            date_ms: Some(1_000),
            size: 10,
            lines: 1,
            body: Some("Text".into()),
            raw_headers: "From: x\r\n".into(),
            unread: true,
            raw: None,
        }
    }

    /// Spiegel-Tabellen wie bis 0.8.0 (ohne `own_call`).
    const OLD_TABLES: &str = "CREATE TABLE mail_messages (
        id INTEGER PRIMARY KEY AUTOINCREMENT, folder TEXT NOT NULL,
        board TEXT NOT NULL DEFAULT '', remote_id TEXT NOT NULL, article_no INTEGER,
        from_addr TEXT NOT NULL DEFAULT '', to_addr TEXT NOT NULL DEFAULT '',
        subject TEXT NOT NULL DEFAULT '', date_ms INTEGER, size INTEGER NOT NULL DEFAULT 0,
        lines INTEGER NOT NULL DEFAULT 0, body TEXT, raw_headers TEXT NOT NULL DEFAULT '',
        unread INTEGER NOT NULL DEFAULT 0, deleted INTEGER NOT NULL DEFAULT 0,
        delete_pending INTEGER NOT NULL DEFAULT 0, gone INTEGER NOT NULL DEFAULT 0,
        error TEXT, created_ms INTEGER NOT NULL, held INTEGER NOT NULL DEFAULT 0,
        raw_body BLOB, encrypted INTEGER NOT NULL DEFAULT 0,
        fetch_pending INTEGER NOT NULL DEFAULT 0, UNIQUE (folder, board, remote_id));
    CREATE INDEX mail_messages_folder ON mail_messages (folder, board, deleted);
    CREATE TABLE mail_groups (name TEXT PRIMARY KEY NOT NULL,
        subscribed INTEGER NOT NULL DEFAULT 0, since_ms INTEGER NOT NULL DEFAULT 0,
        max_age_days INTEGER NOT NULL DEFAULT 30, last_article INTEGER NOT NULL DEFAULT 0,
        article_count INTEGER NOT NULL DEFAULT 0, description TEXT NOT NULL DEFAULT '');
    CREATE TABLE mail_gaps (board TEXT NOT NULL, lo INTEGER NOT NULL, hi INTEGER NOT NULL,
        want INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (board, lo));";

    /// Datenbank mit altem Spiegel: Posteingang (2 Mails, eine ungelesen,
    /// eine lokal gelöschte Marke), Rubrik mit Abo und Stand, Lücke,
    /// Postausgang, letzter Abgleich.
    fn old_db(path: &std::path::Path) {
        drop(Store::open(path).unwrap());
        let c = Connection::open(path).unwrap();
        c.execute_batch("DROP TABLE mail_messages; DROP TABLE mail_groups; DROP TABLE mail_gaps;")
            .unwrap();
        c.execute_batch(OLD_TABLES).unwrap();
        c.execute_batch(
            "INSERT INTO mail_messages (id, folder, board, remote_id, article_no, subject, body,
                unread, deleted, created_ms) VALUES
             (3, 'inbox', '', 'P1', 4, 'Eins', 'Text 1', 1, 0, 1),
             (5, 'inbox', '', 'P2', 5, 'Zwei', 'Text 2', 0, 0, 2),
             (6, 'inbox', '', 'P3', NULL, 'Drei', NULL, 0, 1, 3),
             (9, 'board', 'OEVSV', 'B1', 17, 'Rubrik', 'Text B', 1, 0, 4),
             (12, 'outbox', '', 'local-1', NULL, 'Raus', 'Text O', 0, 0, 5);
             INSERT INTO sqlite_sequence (name, seq) VALUES ('mail_messages', 20)
                ON CONFLICT DO NOTHING;
             UPDATE sqlite_sequence SET seq = 20 WHERE name = 'mail_messages';
             INSERT INTO mail_groups (name, subscribed, since_ms, max_age_days, last_article,
                article_count) VALUES ('OEVSV', 1, 77, 14, 17, 30), ('DX', 0, 0, 30, 0, 8);
             INSERT INTO mail_gaps (board, lo, hi, want) VALUES ('OEVSV', 5, 9, 1);
             INSERT OR REPLACE INTO mail_meta (key, value) VALUES ('last_sync_ms', '123456');",
        )
        .unwrap();
    }

    #[test]
    fn migrate_mail_keeps_everything() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h.db");
        old_db(&path);
        let s = Store::open(&path).unwrap();
        assert_eq!(s.migrate_mail_to("oe2wao-3").unwrap(), 8);
        let m = s.mail_of("OE2WAO");
        let inbox = m.list(MailFolder::Inbox, "", "", 50).unwrap();
        assert_eq!(inbox.len(), 2, "gelöschte Marke bleibt unsichtbar");
        assert!(inbox.iter().all(|x| x.own_call == "OE2WAO"));
        assert!(!m.inbox_empty().unwrap());
        // Die gelöschte Marke bleibt (kein erneutes Holen).
        assert!(m.known_ids(MailFolder::Inbox, "").unwrap().contains("P3"));
        let c = m.counts().unwrap();
        assert_eq!(c.inbox_unread, 1);
        assert_eq!(c.outbox, 1);
        assert_eq!(c.boards, vec![("OEVSV".to_string(), 1)]);
        let g = m.groups().unwrap();
        assert_eq!(g.len(), 2);
        let oevsv = g.iter().find(|g| g.name == "OEVSV").unwrap();
        assert!(oevsv.subscribed);
        assert_eq!(
            (oevsv.since_ms, oevsv.max_age_days, oevsv.last_article),
            (77, 14, 17)
        );
        assert_eq!(m.gaps("OEVSV").unwrap().len(), 1);
        assert_eq!(m.gaps_wanted().unwrap().len(), 1);
        assert_eq!(m.last_sync().unwrap(), Some(123456));
        assert_eq!(
            m.find_rid(MailFolder::Board, "OEVSV", "B1").unwrap(),
            Some(9),
            "Zeilennummern bleiben"
        );
        assert_eq!(s.mail_get(3).unwrap().unwrap().remote_id, "P1");
        // Kennungen werden nicht neu vergeben (AUTOINCREMENT-Stand bleibt).
        let id = m.queue("OE1ABC", "Neu", "x").unwrap();
        assert!(id > 20, "neue Zeile {id} nach dem alten Höchststand");
        // Nach dem Umbau ist die Datenbank vollständig: erneutes Öffnen ändert nichts.
        drop(m);
        drop(s);
        let s = Store::open(&path).unwrap();
        assert_eq!(
            s.mail_of("OE2WAO")
                .list(MailFolder::Inbox, "", "", 50)
                .unwrap()
                .len(),
            2
        );
        assert_eq!(s.mail_of("OE2WAO").last_sync().unwrap(), Some(123456));
    }

    #[test]
    fn migrate_mail_to_is_repeatable() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h.db");
        old_db(&path);
        let s = Store::open(&path).unwrap();
        assert!(s.migrate_mail_to("OE2WAO").unwrap() > 0);
        assert_eq!(s.migrate_mail_to("OE2WAO").unwrap(), 0);
        // Ein anderes Rufzeichen bekommt nichts mehr.
        assert_eq!(s.migrate_mail_to("OE2XKL").unwrap(), 0);
        assert_eq!(s.mail_of("OE2WAO").last_sync().unwrap(), Some(123456));
        assert_eq!(s.mail_of("OE2XKL").last_sync().unwrap(), None);
        // Ohne Rufzeichen bleibt alles unangetastet.
        assert_eq!(s.migrate_mail_to("").unwrap(), 0);
    }

    #[test]
    fn unassigned_rows_are_invisible() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h.db");
        old_db(&path);
        let s = Store::open(&path).unwrap();
        for call in ["OE2WAO", ""] {
            let m = s.mail_of(call);
            assert!(m.list(MailFolder::Inbox, "", "", 50).unwrap().is_empty());
            assert!(m.groups().unwrap().is_empty());
            assert!(m.gaps("OEVSV").unwrap().is_empty());
            assert!(m.outbox().unwrap().is_empty());
            assert!(m.inbox_empty().unwrap());
            assert_eq!(m.last_sync().unwrap(), None);
            assert_eq!(m.counts().unwrap(), Default::default());
        }
        // Ohne Rufzeichen wird nichts angelegt.
        assert!(s.mail_of("").queue("OE1ABC", "x", "y").is_err());
        assert!(s.mail_of("").set_last_sync(1).is_err());
    }

    #[test]
    fn same_bid_for_two_calls() {
        let s = Store::open_memory().unwrap();
        let a = s
            .mail_of("OE2WAO")
            .insert(&new(MailFolder::Board, "OEVSV", "BID1"))
            .unwrap();
        let b = s
            .mail_of("oe2xkl-5")
            .insert(&new(MailFolder::Board, "OEVSV", "BID1"))
            .unwrap();
        assert!(a.is_some() && b.is_some() && a != b);
        assert_eq!(s.mail_get(b.unwrap()).unwrap().unwrap().own_call, "OE2XKL");
        // Innerhalb eines Rufzeichens bleibt die Doppelte erkannt.
        assert_eq!(
            s.mail_of("OE2WAO")
                .insert(&new(MailFolder::Board, "OEVSV", "BID1"))
                .unwrap(),
            None
        );
    }

    #[test]
    fn scope_isolates_calls() {
        let s = Store::open_memory().unwrap();
        let (wao, xkl) = (s.mail_of("OE2WAO"), s.mail_of("OE2XKL"));
        wao.insert(&new(MailFolder::Inbox, "", "P1")).unwrap();
        wao.subscribe("OEVSV", true, 30, 5).unwrap();
        wao.group_set_last("OEVSV", 40).unwrap();
        wao.gap_add("OEVSV", 1, 5).unwrap();
        wao.queue("OE1ABC", "Raus", "x").unwrap();
        wao.set_last_sync(7).unwrap();
        xkl.subscribe("OEVSV", false, 10, 6).unwrap();
        xkl.group_upsert_listed("DX", 3).unwrap();

        assert_eq!(wao.list(MailFolder::Inbox, "", "", 10).unwrap().len(), 1);
        assert!(xkl.list(MailFolder::Inbox, "", "", 10).unwrap().is_empty());
        assert!(xkl.inbox_empty().unwrap());
        assert_eq!(wao.counts().unwrap().inbox_unread, 1);
        assert_eq!(xkl.counts().unwrap(), Default::default());
        assert_eq!(wao.outbox().unwrap().len(), 1);
        assert!(xkl.outbox().unwrap().is_empty());
        assert!(xkl.gaps("OEVSV").unwrap().is_empty());
        assert_eq!(wao.gaps("OEVSV").unwrap().len(), 1);
        assert_eq!(xkl.last_sync().unwrap(), None);
        assert_eq!(wao.last_sync().unwrap(), Some(7));
        let gw = wao.groups().unwrap();
        let gx = xkl.groups().unwrap();
        assert_eq!(gw.len(), 1);
        assert!(gw[0].subscribed);
        assert_eq!(gw[0].last_article, 40);
        assert_eq!(
            gx.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(),
            ["DX", "OEVSV"]
        );
        assert!(gx.iter().all(|g| !g.subscribed && g.last_article == 0));
        // Umbenennen wirkt nur im eigenen Spiegel.
        xkl.group_rename("OEVSV", "NEU").unwrap();
        assert_eq!(wao.groups().unwrap()[0].name, "OEVSV");
    }

    #[test]
    fn prbox_scope_ignores_winlink_rows() {
        use super::super::mail::MailAccount;
        let s = Store::open_memory().unwrap();
        let (m, w) = (s.mail_of("OE2WAO"), s.winlink_of("oe2wao-7"));
        let p = m.insert(&new(MailFolder::Inbox, "", "M1")).unwrap();
        // Gleiche Kennung im selben Ordner: UNIQUE schließt das Konto ein.
        let x = w
            .insert_received(&new(MailFolder::Inbox, "", "M1"), "M1")
            .unwrap();
        assert!(p.is_some() && x.is_some() && p != x);
        w.insert_received(&new(MailFolder::Inbox, "", "W2"), "W2")
            .unwrap()
            .unwrap();
        let q = w
            .queue_mime("OE1ABC", "Winlink raus", b"Mid: Q1\r\n\r\nText", "Q1")
            .unwrap();
        s.mail_mark_read(x.unwrap(), true).unwrap();

        let inbox = m.list(MailFolder::Inbox, "", "", 50).unwrap();
        assert_eq!(inbox.len(), 1);
        assert_eq!(inbox[0].id, p.unwrap());
        assert_eq!(inbox[0].account, MailAccount::PrBox);
        assert_eq!(
            m.known_ids(MailFolder::Inbox, "").unwrap(),
            ["M1".to_string()].into_iter().collect()
        );
        assert!(m.known_ids(MailFolder::Outbox, "").unwrap().is_empty());
        assert!(m.outbox().unwrap().is_empty());
        assert!(m.outbox_sendable().unwrap().is_empty());
        let c = m.counts().unwrap();
        assert_eq!((c.inbox_unread, c.outbox), (1, 0));
        assert_eq!(m.find_rid(MailFolder::Inbox, "", "M1").unwrap(), p);
        assert_eq!(m.find_rid(MailFolder::Outbox, "", "Q1").unwrap(), None);
        // Alle als gelesen: nur die PR-Box-Zeile.
        s.mail_mark_read(x.unwrap(), false).unwrap();
        assert_eq!(m.mark_all_read(MailFolder::Inbox, "").unwrap(), 1);
        assert!(s.mail_get(x.unwrap()).unwrap().unwrap().unread);
        // Winlink-Seite sieht umgekehrt nur ihre Zeilen.
        let wl = w.list(MailFolder::Inbox, "", 50).unwrap();
        assert_eq!(wl.len(), 2);
        assert!(wl.iter().all(|r| r.account == MailAccount::Winlink));
        assert_eq!(wl[0].own_call, "OE2WAO");
        assert_eq!(w.outbox_sendable().unwrap()[0].id, q);
        assert_eq!(w.counts().unwrap().outbox, 1);
        // Leerer Posteingang der PR-Box zählt Winlink nicht mit.
        let o = s.mail_of("OE2XKL");
        s.winlink_of("OE2XKL")
            .insert_received(&new(MailFolder::Inbox, "", "Z1"), "Z1")
            .unwrap();
        assert!(o.inbox_empty().unwrap());
        // Umzug/Löschen des Rufzeichens umfasst beide Konten.
        assert_eq!(s.mail_count_call("OE2WAO").unwrap(), 4);
    }

    #[test]
    fn delete_call_removes_only_its_rows() {
        let s = Store::open_memory().unwrap();
        for call in ["OE2WAO", "OE2XKL"] {
            let m = s.mail_of(call);
            m.insert(&new(MailFolder::Inbox, "", "P1")).unwrap();
            m.insert(&new(MailFolder::Board, "OEVSV", "B1")).unwrap();
            m.subscribe("OEVSV", true, 30, 5).unwrap();
            m.gap_add("OEVSV", 1, 5).unwrap();
            m.set_last_sync(9).unwrap();
        }
        s.mail_of("OE2XKL").queue("OE1ABC", "x", "y").unwrap();
        assert_eq!(s.mail_count_call("oe2xkl").unwrap(), 3);
        assert_eq!(s.mail_delete_call("OE2XKL").unwrap(), 3);
        assert_eq!(s.mail_count_call("OE2XKL").unwrap(), 0);
        let x = s.mail_of("OE2XKL");
        assert!(x.groups().unwrap().is_empty());
        assert!(x.gaps("OEVSV").unwrap().is_empty());
        assert_eq!(x.last_sync().unwrap(), None);
        let w = s.mail_of("OE2WAO");
        assert_eq!(s.mail_count_call("OE2WAO").unwrap(), 2);
        assert_eq!(w.groups().unwrap().len(), 1);
        assert_eq!(w.gaps("OEVSV").unwrap().len(), 1);
        assert_eq!(w.last_sync().unwrap(), Some(9));
    }

    #[test]
    fn unassigned_rows_counted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h.db");
        old_db(&path);
        let s = Store::open(&path).unwrap();
        // 5 Mails, 2 Rubriken, 1 Lücke
        assert_eq!(s.mail_unassigned().unwrap(), 8);
        s.migrate_mail_to("OE2WAO").unwrap();
        assert_eq!(s.mail_unassigned().unwrap(), 0);
    }

    #[test]
    fn mail_migration_owner_recorded_once() {
        let s = Store::open_memory().unwrap();
        // Ohne Kandidat wird nichts gemerkt.
        assert_eq!(s.mail_migration_owner("").unwrap(), None);
        assert_eq!(
            s.mail_migration_owner("oe2xkl-5").unwrap().as_deref(),
            Some("OE2XKL")
        );
        // Ein späterer Kandidat ändert das gemerkte Ziel nicht.
        assert_eq!(
            s.mail_migration_owner("OE2WAO").unwrap().as_deref(),
            Some("OE2XKL")
        );
        assert_eq!(
            s.mail_migration_owner("").unwrap().as_deref(),
            Some("OE2XKL")
        );
    }
}
