//! Vertrauensspeicher: öffentliche Schlüssel der Gegenstellen je erklärtem
//! Rufzeichen (ohne SSID) und der „H gesehen“-Merker je gesehenem Rufzeichen
//! (Protokoll 9.9).

use rusqlite::{params, OptionalExtension};
use serde::Serialize;

use super::{map_err, Store};
use crate::hmode::sec::{fingerprint, normalize_call, verify_keychange, KeyChange};

pub(super) const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS peer_keys (
    call TEXT NOT NULL,
    pubkey BLOB NOT NULL,
    status TEXT NOT NULL,
    first_seen_ms INTEGER NOT NULL,
    last_seen_ms INTEGER NOT NULL,
    PRIMARY KEY (call, pubkey)
);
CREATE TABLE IF NOT EXISTS h_seen (
    call TEXT PRIMARY KEY NOT NULL,
    first_seen_ms INTEGER NOT NULL
);";

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Tabellen dieses Moduls (Teil „Stationen“ der Sicherung).
pub(super) const TABLES: &[&str] = &["peer_keys", "h_seen"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TrustStatus {
    /// Zum ersten Mal gesehen, nicht verglichen.
    Unconfirmed,
    /// Vom Nutzer (Prüfcode) oder per Schlüsselwechsel bestätigt.
    Confirmed,
    /// Neuer Schlüssel zu bekanntem Rufzeichen ohne gültigen Nachweis.
    Disputed,
    /// Durch einen Nachfolger ersetzt.
    Replaced,
}

impl TrustStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            TrustStatus::Unconfirmed => "unconfirmed",
            TrustStatus::Confirmed => "confirmed",
            TrustStatus::Disputed => "disputed",
            TrustStatus::Replaced => "replaced",
        }
    }

    /// Unbekannter Text (beschädigte Datenbank) → vorsichtig „strittig“.
    pub fn parse(s: &str) -> TrustStatus {
        match s {
            "unconfirmed" => TrustStatus::Unconfirmed,
            "confirmed" => TrustStatus::Confirmed,
            "replaced" => TrustStatus::Replaced,
            _ => TrustStatus::Disputed,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeerKey {
    /// Erklärtes Rufzeichen ohne SSID.
    pub call: String,
    pub pubkey: [u8; 32],
    pub status: TrustStatus,
    pub first_seen_ms: i64,
    pub last_seen_ms: i64,
}

/// Ergebnis von [`Store::key_seen`]: alles, was die Engine für Anzeige und
/// Warnung braucht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trust {
    pub status: TrustStatus,
    /// Der Schlüssel war bisher nicht gespeichert.
    pub is_new: bool,
    /// Zum Rufzeichen sind (auch) andere Schlüssel gespeichert.
    pub other_keys: bool,
    /// Ein gültiger KEYCHANGE wurde jetzt angewendet.
    pub keychange_applied: bool,
}

fn row_key(r: &rusqlite::Row) -> rusqlite::Result<Option<PeerKey>> {
    let blob: Vec<u8> = r.get(1)?;
    let status: String = r.get(2)?;
    // Zeilen mit falscher Schlüssellänge (fremde/beschädigte Datei) übergehen.
    let Ok(pubkey) = <[u8; 32]>::try_from(blob.as_slice()) else {
        return Ok(None);
    };
    Ok(Some(PeerKey {
        call: r.get(0)?,
        pubkey,
        status: TrustStatus::parse(&status),
        first_seen_ms: r.get(3)?,
        last_seen_ms: r.get(4)?,
    }))
}

const SELECT: &str = "SELECT call, pubkey, status, first_seen_ms, last_seen_ms FROM peer_keys";

fn lookup(conn: &rusqlite::Connection, call: &str) -> Result<Vec<PeerKey>, String> {
    let mut st = conn
        .prepare(&format!(
            "{SELECT} WHERE call = ?1 ORDER BY first_seen_ms, rowid"
        ))
        .map_err(map_err)?;
    let rows = st.query_map([call], row_key).map_err(map_err)?;
    let mut v = Vec::new();
    for r in rows {
        if let Some(k) = r.map_err(map_err)? {
            v.push(k);
        }
    }
    Ok(v)
}

impl Store {
    /// Alle gespeicherten Schlüssel des Rufzeichens (SSID egal), älteste zuerst.
    pub fn key_lookup(&self, call: &str) -> Result<Vec<PeerKey>, String> {
        lookup(&self.conn, &normalize_call(call)?)
    }

    /// Gegenstelle hat sich mit `pk` unter dem erklärten Rufzeichen `call`
    /// ausgewiesen (Handshake erfolgreich; 9.9). Speichert und entscheidet:
    /// unbekanntes Rufzeichen → „unbestätigt“; bekannter Schlüssel → sein
    /// Status (ein „ersetzter“ wird „strittig“); neuer Schlüssel zu bekanntem
    /// Rufzeichen → „strittig“, außer ein gültiger `keychange` eines
    /// gespeicherten unbestätigten/bestätigten Schlüssels (genau ein
    /// Treffer beim Fingerabdruck) übergibt seinen Status.
    pub fn key_seen(
        &self,
        call: &str,
        pk: &[u8; 32],
        now_ms: i64,
        keychange: Option<&KeyChange>,
    ) -> Result<Trust, String> {
        let call = normalize_call(call)?;
        let tx = self.write_tx()?;
        let keys = lookup(&tx, &call)?;
        let existing = keys.iter().find(|k| &k.pubkey == pk);
        let other_keys = keys.iter().any(|k| &k.pubkey != pk);
        // Gültigen KEYCHANGE auswerten: genau ein gespeicherter Schlüssel mit
        // diesem Fingerabdruck, Status unbestätigt/bestätigt, Signatur stimmt.
        let inherit = keychange.and_then(|kc| {
            let mut hits = keys.iter().filter(|k| fingerprint(&k.pubkey) == kc.old_fp);
            let old = hits.next()?;
            if hits.next().is_some()
                || !matches!(
                    old.status,
                    TrustStatus::Unconfirmed | TrustStatus::Confirmed
                )
                || !verify_keychange(kc, &old.pubkey, &call, pk)
            {
                return None;
            }
            Some(old)
        });
        let (status, is_new, applied) = match (existing, inherit) {
            // Schon mit dem Status des Vorgängers bekannt: nichts ändern.
            (Some(e), Some(old)) if e.status == old.status => (e.status, false, false),
            (Some(e), Some(old)) => {
                let st = old.status;
                set_status(&tx, &call, &e.pubkey, st)?;
                set_status(&tx, &call, &old.pubkey, TrustStatus::Replaced)?;
                (st, false, true)
            }
            (None, Some(old)) => {
                let st = old.status;
                insert(&tx, &call, pk, st, now_ms)?;
                set_status(&tx, &call, &old.pubkey, TrustStatus::Replaced)?;
                (st, true, true)
            }
            (Some(e), None) => {
                // Ein ersetzter Schlüssel taucht wieder auf: strittig.
                let st = if e.status == TrustStatus::Replaced {
                    set_status(&tx, &call, &e.pubkey, TrustStatus::Disputed)?;
                    TrustStatus::Disputed
                } else {
                    e.status
                };
                (st, false, false)
            }
            (None, None) => {
                let st = if keys.is_empty() {
                    TrustStatus::Unconfirmed
                } else {
                    TrustStatus::Disputed
                };
                insert(&tx, &call, pk, st, now_ms)?;
                (st, true, false)
            }
        };
        if !is_new {
            tx.execute(
                "UPDATE peer_keys SET last_seen_ms = ?3 WHERE call = ?1 AND pubkey = ?2 \
                 AND last_seen_ms < ?3",
                params![call, pk.as_slice(), now_ms],
            )
            .map_err(map_err)?;
        }
        tx.commit().map_err(map_err)?;
        Ok(Trust {
            status,
            is_new,
            other_keys,
            keychange_applied: applied,
        })
    }

    /// Nutzerentscheidung (z. B. „Bestätigen“ nach Prüfcode-Vergleich).
    pub fn key_set_status(
        &self,
        call: &str,
        pk: &[u8; 32],
        status: TrustStatus,
    ) -> Result<(), String> {
        let call = normalize_call(call)?;
        let tx = self.write_tx()?;
        require_key(&tx, &call, pk)?;
        set_status(&tx, &call, pk, status)?;
        tx.commit().map_err(map_err)
    }

    /// „Zusätzlich annehmen“: `pk` gilt neben den anderen Schlüsseln
    /// („unbestätigt“; ein bestätigter bleibt bestätigt), die anderen bleiben.
    pub fn key_add_also(&self, call: &str, pk: &[u8; 32]) -> Result<(), String> {
        let call = normalize_call(call)?;
        let tx = self.write_tx()?;
        let cur = require_key(&tx, &call, pk)?;
        if cur != TrustStatus::Confirmed {
            set_status(&tx, &call, pk, TrustStatus::Unconfirmed)?;
        }
        tx.commit().map_err(map_err)
    }

    /// „Ersetzen“: `pk` wird der Schlüssel des Rufzeichens („unbestätigt“; ein
    /// bestätigter bleibt bestätigt), alle anderen werden „ersetzt“.
    pub fn key_replace(&self, call: &str, new_pk: &[u8; 32]) -> Result<(), String> {
        let call = normalize_call(call)?;
        let tx = self.write_tx()?;
        let cur = require_key(&tx, &call, new_pk)?;
        for k in lookup(&tx, &call)? {
            if &k.pubkey != new_pk {
                set_status(&tx, &call, &k.pubkey, TrustStatus::Replaced)?;
            }
        }
        if cur != TrustStatus::Confirmed {
            set_status(&tx, &call, new_pk, TrustStatus::Unconfirmed)?;
        }
        tx.commit().map_err(map_err)
    }

    /// Entfernt den Schlüssel (kein Fehler, wenn er fehlt).
    pub fn key_remove(&self, call: &str, pk: &[u8; 32]) -> Result<(), String> {
        let call = normalize_call(call)?;
        self.conn
            .execute(
                "DELETE FROM peer_keys WHERE call = ?1 AND pubkey = ?2",
                params![call, pk.as_slice()],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Merkt: von diesem gesehenen Rufzeichen (Transport, ohne SSID) kam
    /// schon einmal eine Kennzeile mit `H`.
    pub fn h_seen_mark(&self, call: &str) -> Result<(), String> {
        let call = normalize_call(call)?;
        self.conn
            .execute(
                "INSERT OR IGNORE INTO h_seen (call, first_seen_ms) VALUES (?1, ?2)",
                params![call, now_ms()],
            )
            .map_err(map_err)?;
        Ok(())
    }

    pub fn h_seen(&self, call: &str) -> Result<bool, String> {
        let call = normalize_call(call)?;
        let n: Option<i64> = self
            .conn
            .query_row("SELECT 1 FROM h_seen WHERE call = ?1", [call], |r| r.get(0))
            .optional()
            .map_err(map_err)?;
        Ok(n.is_some())
    }

    /// Kennt hamterm das Rufzeichen schon als Version-3-Gegenstelle: ein
    /// gespeicherter Schlüssel (nicht „ersetzt“) oder `H` schon gesehen
    /// (Grundlage der Herabstufungswarnung, 9.9)? `call` hier das gesehene
    /// Rufzeichen; für Schlüssel gilt dasselbe Rufzeichen ohne SSID.
    pub fn peer_known(&self, call: &str) -> Result<bool, String> {
        if self.h_seen(call)? {
            return Ok(true);
        }
        let call = normalize_call(call)?;
        let n: Option<i64> = self
            .conn
            .query_row(
                "SELECT 1 FROM peer_keys WHERE call = ?1 AND status != 'replaced'",
                [call],
                |r| r.get(0),
            )
            .optional()
            .map_err(map_err)?;
        Ok(n.is_some())
    }
}

fn insert(
    tx: &rusqlite::Connection,
    call: &str,
    pk: &[u8; 32],
    status: TrustStatus,
    now: i64,
) -> Result<(), String> {
    tx.execute(
        "INSERT INTO peer_keys (call, pubkey, status, first_seen_ms, last_seen_ms) \
         VALUES (?1, ?2, ?3, ?4, ?4)",
        params![call, pk.as_slice(), status.as_str(), now],
    )
    .map_err(map_err)?;
    Ok(())
}

fn set_status(
    tx: &rusqlite::Connection,
    call: &str,
    pk: &[u8; 32],
    status: TrustStatus,
) -> Result<(), String> {
    tx.execute(
        "UPDATE peer_keys SET status = ?3 WHERE call = ?1 AND pubkey = ?2",
        params![call, pk.as_slice(), status.as_str()],
    )
    .map_err(map_err)?;
    Ok(())
}

fn require_key(
    tx: &rusqlite::Connection,
    call: &str,
    pk: &[u8; 32],
) -> Result<TrustStatus, String> {
    lookup(tx, call)?
        .into_iter()
        .find(|k| &k.pubkey == pk)
        .map(|k| k.status)
        .ok_or_else(|| "Schlüssel nicht gespeichert".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hmode::sec::{sign_keychange, StationKey};

    fn pk() -> [u8; 32] {
        StationKey::generate().public()
    }

    fn status_of(s: &Store, call: &str, k: &[u8; 32]) -> TrustStatus {
        s.key_lookup(call)
            .unwrap()
            .iter()
            .find(|x| &x.pubkey == k)
            .unwrap()
            .status
    }

    #[test]
    fn first_contact_unconfirmed() {
        let s = Store::open_memory().unwrap();
        let k = pk();
        let t = s.key_seen("OE2ABC", &k, 100, None).unwrap();
        assert_eq!(t.status, TrustStatus::Unconfirmed);
        assert!(t.is_new && !t.other_keys && !t.keychange_applied);
        let l = s.key_lookup("OE2ABC").unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!((l[0].first_seen_ms, l[0].last_seen_ms), (100, 100));
    }

    #[test]
    fn known_key_keeps_status() {
        let s = Store::open_memory().unwrap();
        let k = pk();
        s.key_seen("OE2ABC", &k, 100, None).unwrap();
        s.key_set_status("OE2ABC", &k, TrustStatus::Confirmed)
            .unwrap();
        let t = s.key_seen("OE2ABC", &k, 200, None).unwrap();
        assert_eq!(t.status, TrustStatus::Confirmed);
        assert!(!t.is_new && !t.other_keys);
        let l = s.key_lookup("OE2ABC").unwrap();
        assert_eq!((l[0].first_seen_ms, l[0].last_seen_ms), (100, 200));
    }

    #[test]
    fn new_key_for_known_call_disputed() {
        let s = Store::open_memory().unwrap();
        let (a, b) = (pk(), pk());
        s.key_seen("OE2ABC", &a, 1, None).unwrap();
        let t = s.key_seen("OE2ABC", &b, 2, None).unwrap();
        assert_eq!(t.status, TrustStatus::Disputed);
        assert!(t.is_new && t.other_keys && !t.keychange_applied);
        // Der alte Schlüssel behält seinen Status.
        assert_eq!(status_of(&s, "OE2ABC", &a), TrustStatus::Unconfirmed);
    }

    #[test]
    fn add_also_keeps_both() {
        let s = Store::open_memory().unwrap();
        let (a, b) = (pk(), pk());
        s.key_seen("OE2ABC", &a, 1, None).unwrap();
        s.key_set_status("OE2ABC", &a, TrustStatus::Confirmed)
            .unwrap();
        s.key_seen("OE2ABC", &b, 2, None).unwrap();
        s.key_add_also("OE2ABC", &b).unwrap();
        assert_eq!(status_of(&s, "OE2ABC", &a), TrustStatus::Confirmed);
        assert_eq!(status_of(&s, "OE2ABC", &b), TrustStatus::Unconfirmed);
        // Beim nächsten Kontakt nicht mehr strittig.
        let t = s.key_seen("OE2ABC", &b, 3, None).unwrap();
        assert_eq!(t.status, TrustStatus::Unconfirmed);
        assert!(t.other_keys);
    }

    #[test]
    fn replace_marks_others_replaced() {
        let s = Store::open_memory().unwrap();
        let (a, b, c) = (pk(), pk(), pk());
        s.key_seen("OE2ABC", &a, 1, None).unwrap();
        s.key_set_status("OE2ABC", &a, TrustStatus::Confirmed)
            .unwrap();
        s.key_seen("OE2ABC", &b, 2, None).unwrap();
        s.key_seen("OE2ABC", &c, 3, None).unwrap();
        s.key_replace("OE2ABC", &c).unwrap();
        assert_eq!(status_of(&s, "OE2ABC", &a), TrustStatus::Replaced);
        assert_eq!(status_of(&s, "OE2ABC", &b), TrustStatus::Replaced);
        assert_eq!(status_of(&s, "OE2ABC", &c), TrustStatus::Unconfirmed);
        // Ein ersetzter Schlüssel, der wieder auftaucht, ist strittig.
        let t = s.key_seen("OE2ABC", &a, 4, None).unwrap();
        assert_eq!(t.status, TrustStatus::Disputed);
        assert!(!t.is_new);
        assert_eq!(status_of(&s, "OE2ABC", &a), TrustStatus::Disputed);
        // Andere Rufzeichen bleiben unberührt.
        let d = pk();
        s.key_seen("OE2XYZ", &d, 5, None).unwrap();
        s.key_replace("OE2ABC", &a).unwrap();
        assert_eq!(status_of(&s, "OE2XYZ", &d), TrustStatus::Unconfirmed);
    }

    #[test]
    fn replace_keeps_confirmed_status_of_new_key() {
        let s = Store::open_memory().unwrap();
        let (a, b) = (pk(), pk());
        s.key_seen("OE2ABC", &a, 1, None).unwrap();
        s.key_seen("OE2ABC", &b, 2, None).unwrap();
        s.key_set_status("OE2ABC", &b, TrustStatus::Confirmed)
            .unwrap();
        s.key_replace("OE2ABC", &b).unwrap();
        assert_eq!(status_of(&s, "OE2ABC", &b), TrustStatus::Confirmed);
    }

    #[test]
    fn keychange_inherits_status() {
        let s = Store::open_memory().unwrap();
        let old = StationKey::generate();
        let new = StationKey::generate();
        s.key_seen("OE2ABC", &old.public(), 1, None).unwrap();
        s.key_set_status("OE2ABC", &old.public(), TrustStatus::Confirmed)
            .unwrap();
        let kc = sign_keychange(&old, "OE2ABC", &new.public()).unwrap();
        let t = s.key_seen("OE2ABC", &new.public(), 2, Some(&kc)).unwrap();
        assert_eq!(t.status, TrustStatus::Confirmed);
        assert!(t.is_new && t.keychange_applied);
        assert_eq!(
            status_of(&s, "OE2ABC", &old.public()),
            TrustStatus::Replaced
        );
        // Wiederholung ändert nichts.
        let t = s.key_seen("OE2ABC", &new.public(), 3, Some(&kc)).unwrap();
        assert_eq!(t.status, TrustStatus::Confirmed);
        assert!(!t.keychange_applied);
    }

    #[test]
    fn keychange_invalid_cases_are_ignored() {
        let s = Store::open_memory().unwrap();
        let old = StationKey::generate();
        s.key_seen("OE2ABC", &old.public(), 1, None).unwrap();
        // Falsche Signatur.
        let new = StationKey::generate();
        let mut kc = sign_keychange(&old, "OE2ABC", &new.public()).unwrap();
        kc.sig_old[0] ^= 1;
        let t = s.key_seen("OE2ABC", &new.public(), 2, Some(&kc)).unwrap();
        assert_eq!(t.status, TrustStatus::Disputed);
        assert!(!t.keychange_applied);
        assert_eq!(
            status_of(&s, "OE2ABC", &old.public()),
            TrustStatus::Unconfirmed
        );
        // Unbekannter alter Schlüssel (Fingerabdruck ohne Treffer).
        let other = StationKey::generate();
        let n2 = StationKey::generate();
        let kc = sign_keychange(&other, "OE2ABC", &n2.public()).unwrap();
        assert_eq!(
            s.key_seen("OE2ABC", &n2.public(), 3, Some(&kc))
                .unwrap()
                .status,
            TrustStatus::Disputed
        );
        // Signatur über ein anderes Rufzeichen.
        let n3 = StationKey::generate();
        let kc = sign_keychange(&old, "OE9ZZZ", &n3.public()).unwrap();
        assert_eq!(
            s.key_seen("OE2ABC", &n3.public(), 4, Some(&kc))
                .unwrap()
                .status,
            TrustStatus::Disputed
        );
        // Neuer Schlüssel = alter Schlüssel (old_fp == Fingerabdruck von id).
        let kc = sign_keychange(&old, "OE2ABC", &old.public()).unwrap();
        let t = s.key_seen("OE2ABC", &old.public(), 5, Some(&kc)).unwrap();
        assert!(!t.keychange_applied);
        assert_eq!(t.status, TrustStatus::Unconfirmed);
    }

    #[test]
    fn keychange_from_disputed_or_replaced_key_is_ignored() {
        let s = Store::open_memory().unwrap();
        let a = StationKey::generate();
        let d = StationKey::generate();
        let n = StationKey::generate();
        s.key_seen("OE2ABC", &a.public(), 1, None).unwrap();
        s.key_seen("OE2ABC", &d.public(), 2, None).unwrap(); // strittig
        let kc = sign_keychange(&d, "OE2ABC", &n.public()).unwrap();
        assert_eq!(
            s.key_seen("OE2ABC", &n.public(), 3, Some(&kc))
                .unwrap()
                .status,
            TrustStatus::Disputed
        );
        // Ersetzter Schlüssel unterschreibt einen Nachfolger: ignoriert.
        s.key_replace("OE2ABC", &a.public()).unwrap(); // d wird ersetzt
        let n2 = StationKey::generate();
        let kc = sign_keychange(&d, "OE2ABC", &n2.public()).unwrap();
        assert_eq!(
            s.key_seen("OE2ABC", &n2.public(), 4, Some(&kc))
                .unwrap()
                .status,
            TrustStatus::Disputed
        );
    }

    #[test]
    fn keychange_upgrades_known_disputed_new_key() {
        let s = Store::open_memory().unwrap();
        let old = StationKey::generate();
        let new = StationKey::generate();
        s.key_seen("OE2ABC", &old.public(), 1, None).unwrap();
        s.key_set_status("OE2ABC", &old.public(), TrustStatus::Confirmed)
            .unwrap();
        // Neuer Schlüssel zuerst ohne KEYCHANGE gesehen: strittig.
        assert_eq!(
            s.key_seen("OE2ABC", &new.public(), 2, None).unwrap().status,
            TrustStatus::Disputed
        );
        let kc = sign_keychange(&old, "OE2ABC", &new.public()).unwrap();
        let t = s.key_seen("OE2ABC", &new.public(), 3, Some(&kc)).unwrap();
        assert_eq!(t.status, TrustStatus::Confirmed);
        assert!(t.keychange_applied && !t.is_new);
        assert_eq!(
            status_of(&s, "OE2ABC", &old.public()),
            TrustStatus::Replaced
        );
    }

    #[test]
    fn ssid_ignored() {
        let s = Store::open_memory().unwrap();
        let k = pk();
        s.key_seen("OE2ABC-8", &k, 1, None).unwrap();
        let t = s.key_seen("oe2abc", &k, 2, None).unwrap();
        assert!(!t.is_new);
        assert_eq!(s.key_lookup("OE2ABC-3").unwrap().len(), 1);
        s.key_remove("OE2ABC-1", &k).unwrap();
        assert!(s.key_lookup("OE2ABC").unwrap().is_empty());
        assert!(s.key_seen("DL?", &k, 3, None).is_err());
    }

    #[test]
    fn remove_and_set_status_unknown_key() {
        let s = Store::open_memory().unwrap();
        let k = pk();
        assert!(s
            .key_set_status("OE2ABC", &k, TrustStatus::Confirmed)
            .is_err());
        s.key_seen("OE2ABC", &k, 1, None).unwrap();
        s.key_remove("OE2ABC", &k).unwrap();
        // Nach dem Entfernen ist der Schlüssel wieder neu, das Rufzeichen unbekannt.
        let t = s.key_seen("OE2ABC", &k, 2, None).unwrap();
        assert!(t.is_new && t.status == TrustStatus::Unconfirmed);
    }

    #[test]
    fn h_seen_by_call_without_ssid() {
        let s = Store::open_memory().unwrap();
        assert!(!s.h_seen("OE2XZR-8").unwrap());
        s.h_seen_mark("oe2xzr-8").unwrap();
        s.h_seen_mark("OE2XZR").unwrap();
        assert!(s.h_seen("OE2XZR").unwrap());
        assert!(s.h_seen("OE2XZR-3").unwrap());
        assert!(!s.h_seen("OE2XYZ").unwrap());
        assert!(s.h_seen("???").is_err());
    }

    #[test]
    fn peer_known_by_key_or_h() {
        let s = Store::open_memory().unwrap();
        let k = pk();
        assert!(!s.peer_known("OE2ABC").unwrap());
        s.key_seen("OE2ABC", &k, 1, None).unwrap();
        assert!(s.peer_known("OE2ABC-2").unwrap());
        s.h_seen_mark("OE2XYZ").unwrap();
        assert!(s.peer_known("OE2XYZ").unwrap());
        // Nur ein ersetzter Schlüssel zählt nicht (9.9).
        let k2 = pk();
        s.key_seen("OE2REP", &k2, 1, None).unwrap();
        let k3 = pk();
        s.key_seen("OE2REP", &k3, 2, None).unwrap();
        s.key_replace("OE2REP", &k3).unwrap();
        s.key_remove("OE2REP", &k3).unwrap();
        assert!(!s.peer_known("OE2REP").unwrap());
    }

    #[test]
    fn peer_keys_survive_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("h.db");
        let k = pk();
        {
            let s = Store::open(&p).unwrap();
            s.key_seen("OE2ABC", &k, 1, None).unwrap();
            s.h_seen_mark("OE2ABC").unwrap();
        }
        let s = Store::open(&p).unwrap();
        assert_eq!(s.key_lookup("OE2ABC").unwrap().len(), 1);
        assert!(s.h_seen("OE2ABC").unwrap());
    }

    #[test]
    fn existing_db_without_peer_tables_gets_them() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("h.db");
        {
            let s = Store::open(&p).unwrap();
            drop(s);
            let c = rusqlite::Connection::open(&p).unwrap();
            c.execute_batch("DROP TABLE peer_keys; DROP TABLE h_seen;")
                .unwrap();
        }
        let s = Store::open(&p).unwrap();
        s.key_seen("OE2ABC", &pk(), 1, None).unwrap();
        s.h_seen_mark("OE2ABC").unwrap();
    }

    #[test]
    fn decisions_on_unknown_key_fail() {
        let s = Store::open_memory().unwrap();
        assert!(s.key_add_also("OE2ABC", &pk()).is_err());
        assert!(s.key_replace("OE2ABC", &pk()).is_err());
    }
}
