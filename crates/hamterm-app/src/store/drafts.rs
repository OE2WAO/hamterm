//! Entwürfe je Mail-Konto (Ordner `drafts`): nur lokal, nie gesendet und
//! von keinem Abgleich berührt. Eine Zeile in `mail_messages` mit
//! `folder = 'drafts'`; `to_addr`, `subject` und `body` für Liste und
//! Suche, alle Felder des Schreibfensters als JSON in der Spalte `draft`.

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::mail::{line_count, now_ms, MailAccount};
use super::mail_scope::NO_CALL;
use super::{map_err, Store};

/// Entwurf nicht (mehr) vorhanden oder gehört nicht zu diesem Konto.
pub const MSG_DRAFT_NOT_FOUND: &str = "Entwurf nicht gefunden";

/// Inhalt eines Entwurfs: alle Felder des Schreibfensters. Anhänge nur als
/// Pfade (die Dateien werden erst beim Senden gelesen); `encrypt` ist der
/// Schalter „Verschlüsseln“, der Entwurf selbst liegt lokal im Klartext wie
/// der eigene Text im Postausgang.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DraftData {
    pub to: String,
    pub cc: String,
    pub subject: String,
    pub body: String,
    pub files: Vec<String>,
    /// Antwort auf diese Mail (Kennung), falls eine.
    pub reply_to: Option<i64>,
    pub encrypt: bool,
    /// Schalter „Signatur“; fehlt in älteren Entwürfen = an.
    #[serde(default = "signature_on")]
    pub signature: bool,
    /// Rubrik-Beitrag (PR-Box): Rubrik (Kurzname) und Verteiler.
    pub board: Option<String>,
    pub dist: Option<String>,
}

fn signature_on() -> bool {
    true
}

/// Entwurf anlegen (`id` = `None`) oder ändern; liefert die Kennung. Ändern
/// nur, wenn `id` ein Entwurf dieses Rufzeichens und Kontos ist.
pub(super) fn save(
    store: &Store,
    call: &str,
    account: MailAccount,
    id: Option<i64>,
    d: &DraftData,
) -> Result<i64, String> {
    let json = serde_json::to_string(d).map_err(|e| e.to_string())?;
    let now = now_ms();
    let c = &store.conn;
    match id {
        Some(id) => {
            let n = c
                .execute(
                    "UPDATE mail_messages SET to_addr = ?4, subject = ?5, body = ?6, size = ?7, \
                     lines = ?8, date_ms = ?9, draft = ?10 WHERE id = ?1 AND own_call = ?2 \
                     AND account = ?3 AND folder = 'drafts'",
                    params![
                        id,
                        call,
                        account.as_str(),
                        d.to,
                        d.subject,
                        d.body,
                        d.body.len() as i64,
                        line_count(&d.body),
                        now,
                        json
                    ],
                )
                .map_err(map_err)?;
            if n == 0 {
                return Err(MSG_DRAFT_NOT_FOUND.into());
            }
            Ok(id)
        }
        None => {
            c.execute(
                "INSERT INTO mail_messages (own_call, account, folder, board, remote_id, \
                 to_addr, subject, date_ms, size, lines, body, created_ms, draft) \
                 VALUES (?1, ?2, 'drafts', '', 'draft-' || lower(hex(randomblob(8))), \
                 ?3, ?4, ?5, ?6, ?7, ?8, ?5, ?9)",
                params![
                    call,
                    account.as_str(),
                    d.to,
                    d.subject,
                    now,
                    d.body.len() as i64,
                    line_count(&d.body),
                    d.body,
                    json
                ],
            )
            .map_err(map_err)?;
            Ok(c.last_insert_rowid())
        }
    }
}

/// Inhalt eines Entwurfs dieses Rufzeichens und Kontos.
pub(super) fn get(
    store: &Store,
    call: &str,
    account: MailAccount,
    id: i64,
) -> Result<Option<DraftData>, String> {
    let row: Option<(Option<String>, String, String, Option<String>)> = store
        .conn
        .query_row(
            "SELECT draft, to_addr, subject, body FROM mail_messages WHERE id = ?1 \
             AND own_call = ?2 AND account = ?3 AND folder = 'drafts'",
            params![id, call, account.as_str()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .map_err(map_err)?;
    Ok(row.map(|(json, to, subject, body)| {
        // Ohne lesbares JSON wenigstens Empfänger, Betreff und Text.
        json.and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_else(|| DraftData {
                to,
                subject,
                body: body.unwrap_or_default(),
                signature: true,
                ..Default::default()
            })
    }))
}

/// Entwurf ganz löschen; `false`, wenn `id` kein Entwurf dieses Rufzeichens
/// und Kontos ist.
pub(super) fn delete(
    store: &Store,
    call: &str,
    account: MailAccount,
    id: i64,
) -> Result<bool, String> {
    let n = store
        .conn
        .execute(
            "DELETE FROM mail_messages WHERE id = ?1 AND own_call = ?2 AND account = ?3 \
             AND folder = 'drafts'",
            params![id, call, account.as_str()],
        )
        .map_err(map_err)?;
    Ok(n > 0)
}

impl Store {
    /// Entwurf `id` des Rufzeichens `call` in das Konto `account`
    /// verschieben; `false`, wenn `id` kein Entwurf dieses Rufzeichens ist.
    pub fn mail_draft_move(
        &self,
        call: &str,
        id: i64,
        account: MailAccount,
    ) -> Result<bool, String> {
        let call = crate::own_calls::base_call(call);
        let key = if call.is_empty() { NO_CALL } else { &call };
        let n = self
            .conn
            .execute(
                "UPDATE mail_messages SET account = ?3 WHERE id = ?1 AND own_call = ?2 AND folder = 'drafts'",
                params![id, key, account.as_str()],
            )
            .map_err(map_err)?;
        Ok(n > 0)
    }

    /// Entwurf von `call` im Konto `account` speichern (`id` = `None`: neu)
    /// in einer Schreib-Transaktion: gehört der Entwurf `id` desselben
    /// Rufzeichens dem anderen Konto („Senden über“ geändert), wandert er
    /// zuerst dorthin. Liefert die Kennung.
    pub fn mail_draft_save(
        &self,
        call: &str,
        account: MailAccount,
        id: Option<i64>,
        draft: &DraftData,
    ) -> Result<i64, String> {
        let tx = self.write_tx()?;
        if let Some(id) = id {
            self.mail_draft_move(call, id, account)?;
        }
        let id = match account {
            MailAccount::PrBox => self.mail_of(call).save_draft(id, draft)?,
            MailAccount::Winlink => self.winlink_of(call).save_draft(id, draft)?,
        };
        tx.commit().map_err(map_err)?;
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::super::mail::{MailAccount, MailFolder};
    use super::super::Store;
    use super::*;

    fn data(subject: &str) -> DraftData {
        DraftData {
            to: "OE1ABC @ OE1XAB".into(),
            cc: String::new(),
            subject: subject.into(),
            body: "Hallo\nZweite Zeile\n".into(),
            files: vec!["C:\\temp\\bild.jpg".into()],
            reply_to: Some(7),
            encrypt: true,
            signature: false,
            board: None,
            dist: None,
        }
    }

    #[test]
    fn signature_flag_survives_and_defaults_on() {
        let d: DraftData = serde_json::from_str(r#"{"to":"A","subject":"S","body":"B"}"#).unwrap();
        assert!(d.signature, "alte Entwürfe ohne Feld: Signatur an");
        let off = data("x");
        let j = serde_json::to_string(&off).unwrap();
        let back: DraftData = serde_json::from_str(&j).unwrap();
        assert!(!back.signature);
    }

    #[test]
    fn draft_save_update_delete() {
        let s = Store::open_memory().unwrap();
        let p = s.mail_of("OE2WAO-1");
        let id = p.save_draft(None, &data("Erster")).unwrap();
        // Liste im Ordner Entwürfe: Betreff, Empfänger, Text-Vorschau.
        let l = p.list(MailFolder::Drafts, "", "", 50).unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].id, id);
        assert_eq!(l[0].folder, MailFolder::Drafts);
        assert_eq!(l[0].account, MailAccount::PrBox);
        assert_eq!(l[0].to_addr, "OE1ABC @ OE1XAB");
        assert_eq!(l[0].subject, "Erster");
        // Suche findet das Rufzeichen im Empfänger (Entwürfe haben keinen Absender).
        assert_eq!(
            p.list(MailFolder::Drafts, "", "oe1abc", 50).unwrap().len(),
            1
        );
        assert!(p
            .list(MailFolder::Drafts, "", "DL9", 50)
            .unwrap()
            .is_empty());
        // Lokal gespeichert, nie als verschlüsselte Mail markiert.
        assert!(!l[0].encrypted);
        assert_eq!(p.draft(id).unwrap(), Some(data("Erster")));
        assert_eq!(p.counts().unwrap().drafts, 1);
        // Ändern: gleiche Zeile.
        let mut d = data("Geändert");
        d.files.clear();
        d.encrypt = false;
        assert_eq!(p.save_draft(Some(id), &d).unwrap(), id);
        assert_eq!(p.draft(id).unwrap(), Some(d.clone()));
        let m = s.mail_get(id).unwrap().unwrap();
        assert_eq!(m.subject, "Geändert");
        assert_eq!(m.body.as_deref(), Some("Hallo\nZweite Zeile\n"));
        assert_eq!(p.counts().unwrap().drafts, 1);
        // Unbekannte oder fremde Kennung: Fehler, nichts angelegt.
        assert!(p.save_draft(Some(id + 100), &d).is_err());
        assert!(s.mail_of("OE2XKL").save_draft(Some(id), &d).is_err());
        assert!(s.winlink_of("OE2WAO").save_draft(Some(id), &d).is_err());
        assert!(s.winlink_of("OE2WAO").draft(id).unwrap().is_none());
        // Eine Postausgangs-Mail ist kein Entwurf.
        let q = p.queue("OE1ABC", "Raus", "x").unwrap();
        assert!(p.save_draft(Some(q), &d).is_err());
        assert!(!p.delete_draft(q).unwrap());
        assert!(p.draft(q).unwrap().is_none());
        // Ohne Rufzeichen nichts anlegen.
        assert!(s.mail_of("").save_draft(None, &d).is_err());
        // Löschen entfernt die Zeile ganz (auch über das allgemeine Löschen).
        assert!(p.delete_draft(id).unwrap());
        assert!(s.mail_get(id).unwrap().is_none());
        assert!(!p.delete_draft(id).unwrap());
        let id2 = p.save_draft(None, &d).unwrap();
        s.mail_delete_local(id2).unwrap();
        assert!(s.mail_get(id2).unwrap().is_none());
        assert_eq!(p.counts().unwrap().drafts, 0);
        // Winlink genauso, getrennt von der PR-Box.
        let w = s.winlink_of("OE2WAO");
        let wid = w.save_draft(None, &data("Winlink")).unwrap();
        assert_eq!(w.list(MailFolder::Drafts, "", 50).unwrap().len(), 1);
        assert!(p.list(MailFolder::Drafts, "", "", 50).unwrap().is_empty());
        assert_eq!(w.counts().unwrap().drafts, 1);
        assert_eq!(p.counts().unwrap().drafts, 0);
        assert!(w.delete_local(wid).unwrap());
        assert!(s.mail_get(wid).unwrap().is_none());
    }

    #[test]
    fn draft_move_between_accounts() {
        let s = Store::open_memory().unwrap();
        let p = s.mail_of("OE2WAO");
        let w = s.winlink_of("OE2WAO");
        let id = p.save_draft(None, &data("Wandert")).unwrap();
        assert!(s
            .mail_draft_move("OE2WAO", id, MailAccount::Winlink)
            .unwrap());
        assert!(p.list(MailFolder::Drafts, "", "", 50).unwrap().is_empty());
        let l = w.list(MailFolder::Drafts, "", 50).unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].id, id);
        assert_eq!(l[0].account, MailAccount::Winlink);
        assert_eq!(w.draft(id).unwrap(), Some(data("Wandert")));
        // Jetzt gehört er Winlink: Ändern über die PR-Box geht nicht mehr.
        assert!(p.save_draft(Some(id), &data("x")).is_err());
        assert_eq!(w.save_draft(Some(id), &data("Neu")).unwrap(), id);
        // Zurück zur PR-Box.
        assert!(s.mail_draft_move("OE2WAO", id, MailAccount::PrBox).unwrap());
        assert_eq!(p.draft(id).unwrap().unwrap().subject, "Neu");
        assert!(w.list(MailFolder::Drafts, "", 50).unwrap().is_empty());
        // Nur Entwürfe wandern.
        let q = p.queue("OE1ABC", "Raus", "x").unwrap();
        assert!(!s
            .mail_draft_move("OE2WAO", q, MailAccount::Winlink)
            .unwrap());
        assert_eq!(s.mail_get(q).unwrap().unwrap().account, MailAccount::PrBox);
        assert!(!s
            .mail_draft_move("OE2WAO", 9999, MailAccount::Winlink)
            .unwrap());
        // Fremdes Rufzeichen verschiebt nichts.
        assert!(!s
            .mail_draft_move("OE2XKL", id, MailAccount::Winlink)
            .unwrap());
        assert_eq!(s.mail_get(id).unwrap().unwrap().account, MailAccount::PrBox);
        // Speichern mit Kontowechsel in einem Schritt (verschiebt und ändert).
        assert_eq!(
            s.mail_draft_save("OE2WAO", MailAccount::Winlink, Some(id), &data("Beides"))
                .unwrap(),
            id
        );
        assert_eq!(w.draft(id).unwrap().unwrap().subject, "Beides");
        assert!(s
            .mail_draft_save("OE2XKL", MailAccount::PrBox, Some(id), &data("x"))
            .is_err());
        assert_eq!(
            s.mail_get(id).unwrap().unwrap().account,
            MailAccount::Winlink
        );
    }

    #[test]
    fn drafts_never_in_store_sync_paths() {
        let s = Store::open_memory().unwrap();
        let p = s.mail_of("OE2WAO");
        let w = s.winlink_of("OE2WAO");
        let pd = p.save_draft(None, &data("PR-Entwurf")).unwrap();
        let wd = w.save_draft(None, &data("WL-Entwurf")).unwrap();
        // Weder Postausgang noch Versand noch Zähler des Postausgangs.
        assert!(p.outbox().unwrap().is_empty());
        assert!(p.outbox_sendable().unwrap().is_empty());
        assert!(w.outbox_sendable().unwrap().is_empty());
        assert_eq!(p.counts().unwrap().outbox, 0);
        assert_eq!(w.counts().unwrap().outbox, 0);
        assert!(p.pending_deletes().unwrap().is_empty());
        assert!(p.fetch_pending().unwrap().is_empty());
        assert!(!w
            .known_mids()
            .unwrap()
            .iter()
            .any(|m| m.starts_with("draft-")));
        assert!(p.inbox_empty().unwrap());
        // „Verschwunden“-Markierung fasst sie nicht an.
        p.set_gone(MailFolder::Inbox, &Default::default()).unwrap();
        for id in [pd, wd] {
            let m = s.mail_get(id).unwrap().unwrap();
            assert_eq!(m.folder, MailFolder::Drafts);
            assert!(!m.gone && !m.delete_pending);
            assert_eq!(m.board, "");
        }
    }
}
