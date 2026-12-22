//! Gruppenschlüssel (Protokoll 9.8): Name, Kennung und der Schlüssel selbst.
//! Der Schlüssel liegt nie im Klartext in der Datenbank, sondern mit dem
//! lokalen Tresor-Schlüssel versiegelt (`Vault::seal_local`). Ohne nutzbaren
//! Tresor lassen sich die Namen auflisten, Schlüssel aber weder verwenden
//! noch exportieren.
//!
//! Sicherung: Die Zeilen (lokal versiegelt) gehören zum Teil „Stationen“.
//! Ein Backup mit Passwort (Teil „Passwörter“) trägt die Schlüssel zusätzlich
//! als eigenen Eintrag `group_keys.bin` im verschlüsselten ZIP, nur im
//! Arbeitsspeicher aufgebaut (nie als Klartext in einer Datei, auch nicht in
//! der Datenbank-Momentaufnahme). Beim Einspielen werden sie direkt aus dem
//! Speicher mit dem Tresor des Zielrechners versiegelt und je Kennung
//! vereinigt (lokal lesbare Zeile gewinnt). Sicherungen ohne Passwort
//! enthalten nur die lokal versiegelten Zeilen; auf einem anderen Rechner
//! sind sie „nicht lesbar“ und lassen sich durch erneutes Einlesen ersetzen.

use rusqlite::{params, OptionalExtension};
use zeroize::Zeroizing;

use super::{map_err, Store};
use crate::groupkey::{check_name, GroupKey};
use crate::hmode::sec::group_id;
use crate::vault::Vault;

pub(super) const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS group_keys (
    id BLOB PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    key BLOB NOT NULL,
    created_ms INTEGER NOT NULL
);";

/// Tabellen dieses Moduls (Teil „Stationen“ der Sicherung).
pub(super) const TABLES: &[&str] = &["group_keys"];

pub const MSG_EXISTS: &str = "Gruppenschlüssel schon vorhanden";
const MSG_UNREADABLE: &str = "Gruppenschlüssel nicht lesbar (anderer Rechner oder beschädigt)";
const MSG_NO_VAULT: &str = "Passwortspeicher nicht verfügbar: Gruppenschlüssel nicht nutzbar";

/// Länge eines unversiegelten Schlüssels (nie gespeichert; solche Zeilen
/// gelten als unlesbar).
const PLAIN_LEN: usize = 32;
const BIN_MAGIC: &[u8] = b"HTGK1";
const MAX_BIN_KEYS: usize = 1000;

/// Anzeige eines Gruppenschlüssels, nie geheimes Material.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupKeyInfo {
    pub id: [u8; 4],
    pub name: String,
    pub created_ms: i64,
    /// Ob der lokale Tresor den Schlüssel öffnen kann; `None` = unbekannt
    /// (bei [`Store::group_key_list`], das den Tresor nicht anfasst).
    pub readable: Option<bool>,
}

/// Rohzeile (Kennung, versiegelter Inhalt).
pub type RawRow = (Vec<u8>, Vec<u8>);
/// Rohzeile mit Name (Kennung, Name, versiegelter Inhalt).
pub type NamedRow = (Vec<u8>, String, Vec<u8>);

fn to_id(blob: &[u8]) -> Option<[u8; 4]> {
    <[u8; 4]>::try_from(blob).ok()
}

/// Eine versiegelte Zeile, bereit zum Speichern.
pub struct SealedRow {
    pub id: [u8; 4],
    pub name: String,
    pub sealed: Vec<u8>,
}

/// Kann `vault` den Inhalt öffnen und passt der Schlüssel zur Kennung?
fn row_readable(vault: &mut Vault, id: &[u8; 4], sealed: &[u8]) -> bool {
    if sealed.len() == PLAIN_LEN {
        return false;
    }
    match vault.open_local(sealed) {
        Ok(p) => <[u8; 32]>::try_from(p.as_slice()).is_ok_and(|k| &group_id(&k) == id),
        Err(_) => false,
    }
}

/// Plant das Einspielen von `keys`: Schlüssel, deren Kennung schon lesbar
/// vorhanden ist (lokal gewinnt), entfallen; Kennungen mit einer Zeile, die
/// dieser Tresor nicht öffnen kann, werden ersetzt. `existing` = Zeilen
/// aus [`Store::group_key_rows`].
pub fn plan_import(
    existing: &[RawRow],
    vault: &mut Vault,
    keys: &[GroupKey],
) -> Result<Vec<SealedRow>, String> {
    let mut out: Vec<SealedRow> = Vec::new();
    for g in keys {
        let id = g.id();
        if out.iter().any(|r| r.id == id) {
            continue;
        }
        if let Some((_, sealed)) = existing.iter().find(|(i, _)| i.as_slice() == id) {
            if row_readable(vault, &id, sealed) {
                continue;
            }
        }
        out.push(SealedRow {
            id,
            name: check_name(&g.name)?,
            sealed: vault.seal_local(g.key.as_ref())?,
        });
    }
    Ok(out)
}

/// Öffnet eine versiegelte Zeile mit `open` (Tresor) und prüft, dass der
/// Schlüssel zur Kennung passt. Klartext-Zeilen (32 Byte) und vertauschte
/// Zeilen werden nie benutzt.
pub fn unseal_row(
    id: &[u8; 4],
    name: String,
    sealed: &[u8],
    open: impl FnOnce(&[u8]) -> Result<Zeroizing<Vec<u8>>, String>,
) -> Result<GroupKey, String> {
    if sealed.len() == PLAIN_LEN {
        return Err(MSG_UNREADABLE.into());
    }
    let plain = open(sealed)?;
    let mut key = Zeroizing::new([0u8; 32]);
    if plain.len() != key.len() {
        return Err(MSG_UNREADABLE.into());
    }
    key.copy_from_slice(&plain);
    // Eine vertauschte Zeile (Name/Kennung passen nicht zum Schlüssel)
    // wird nie benutzt.
    if &group_id(&key) != id {
        return Err(MSG_UNREADABLE.into());
    }
    Ok(GroupKey { name, key })
}

impl Store {
    /// Rohzeilen (Kennung, versiegelter Inhalt) für [`plan_import`].
    pub fn group_key_rows(&self) -> Result<Vec<RawRow>, String> {
        let mut st = self
            .conn
            .prepare("SELECT id, key FROM group_keys")
            .map_err(map_err)?;
        let r = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(map_err)?;
        r.collect::<Result<_, _>>().map_err(map_err)
    }

    /// Schreibt die geplanten Zeilen (ersetzt gleiche Kennungen) in einer
    /// Transaktion.
    pub fn group_key_apply(&self, rows: &[SealedRow], now_ms: i64) -> Result<(), String> {
        let tx = self.write_tx()?;
        for r in rows {
            tx.execute(
                "INSERT INTO group_keys (id, name, key, created_ms) VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT(id) DO UPDATE SET name = ?2, key = ?3, created_ms = ?4",
                params![r.id.as_slice(), r.name, r.sealed, now_ms],
            )
            .map_err(map_err)?;
        }
        tx.commit().map_err(map_err)
    }

    /// Speichert den Schlüssel versiegelt. Eine schon lesbar vorhandene
    /// Kennung ergibt „schon vorhanden“ und ändert nichts; eine Zeile, die
    /// dieser Tresor nicht öffnen kann (fremd versiegelt), wird ersetzt.
    pub fn group_key_add(
        &self,
        vault: &mut Vault,
        g: &GroupKey,
        now_ms: i64,
    ) -> Result<[u8; 4], String> {
        let id = g.id();
        check_name(&g.name)?;
        let plan = plan_import(&self.group_key_rows()?, vault, std::slice::from_ref(g))?;
        if plan.is_empty() {
            return Err(MSG_EXISTS.into());
        }
        self.group_key_apply(&plan, now_ms)?;
        Ok(id)
    }

    /// Alle Gruppenschlüssel (ohne Tresor, `readable` = `None`), älteste zuerst.
    pub fn group_key_list(&self) -> Result<Vec<GroupKeyInfo>, String> {
        let mut st = self
            .conn
            .prepare("SELECT id, name, created_ms FROM group_keys ORDER BY created_ms, rowid")
            .map_err(map_err)?;
        let rows = st
            .query_map([], |r| {
                Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, String>(1)?, r.get(2)?))
            })
            .map_err(map_err)?;
        let mut v = Vec::new();
        for r in rows {
            let (id, name, created_ms) = r.map_err(map_err)?;
            // Zeilen mit falscher Kennungslänge (fremde Datei) übergehen.
            if let Some(id) = to_id(&id) {
                v.push(GroupKeyInfo {
                    id,
                    name,
                    created_ms,
                    readable: None,
                });
            }
        }
        Ok(v)
    }

    /// Wie [`Store::group_key_list`], prüft aber mit dem Tresor, welche
    /// Schlüssel lesbar sind (`readable` = `Some`; ohne nutzbaren Tresor `None`).
    pub fn group_key_list_checked(&self, vault: &mut Vault) -> Result<Vec<GroupKeyInfo>, String> {
        let mut list = self.group_key_list()?;
        if !vault.available() {
            return Ok(list);
        }
        let rows = self.group_key_rows()?;
        for g in &mut list {
            if let Some((_, sealed)) = rows.iter().find(|(i, _)| i.as_slice() == g.id) {
                g.readable = Some(row_readable(vault, &g.id, sealed));
            }
        }
        Ok(list)
    }

    /// Kennungen der eigenen Gruppenschlüssel (für die Engine).
    pub fn group_key_ids(&self) -> Result<Vec<[u8; 4]>, String> {
        Ok(self.group_key_list()?.into_iter().map(|g| g.id).collect())
    }

    /// Öffnet den Schlüssel zur Kennung (für Engine und Export). `None`,
    /// wenn die Kennung unbekannt ist; Fehler, wenn der Tresor ihn nicht
    /// öffnen kann oder der Inhalt nicht zur Kennung passt.
    pub fn group_key_get(
        &self,
        vault: &mut Vault,
        id: &[u8; 4],
    ) -> Result<Option<GroupKey>, String> {
        let Some((name, sealed)) = self.group_key_sealed(id)? else {
            return Ok(None);
        };
        if !vault.available() {
            return Err(MSG_NO_VAULT.into());
        }
        unseal_row(id, name, &sealed, |s| vault.open_local(s)).map(Some)
    }

    /// Name und versiegelter Inhalt zur Kennung (ohne Tresor; öffnen mit
    /// [`unseal_row`]). `None`, wenn die Kennung unbekannt ist.
    pub fn group_key_sealed(&self, id: &[u8; 4]) -> Result<Option<(String, Vec<u8>)>, String> {
        self.conn
            .query_row(
                "SELECT name, key FROM group_keys WHERE id = ?1",
                [id.as_slice()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(map_err)
    }

    /// Löscht den Schlüssel (kein Fehler, wenn er fehlt).
    pub fn group_key_remove(&self, id: &[u8; 4]) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM group_keys WHERE id = ?1", [id.as_slice()])
            .map_err(map_err)?;
        Ok(())
    }

    /// Alle Zeilen mit Namen (Kennung, Name, versiegelter Inhalt); damit lässt
    /// sich [`export_bin`] ohne gleichzeitigen Zugriff auf Speicher und Tresor
    /// aufrufen.
    pub fn group_key_sealed_rows(&self) -> Result<Vec<NamedRow>, String> {
        let mut st = self
            .conn
            .prepare("SELECT id, name, key FROM group_keys ORDER BY created_ms, rowid")
            .map_err(map_err)?;
        let r = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(map_err)?;
        r.collect::<Result<_, _>>().map_err(map_err)
    }

    /// [`export_bin`] über die eigenen Zeilen.
    pub fn group_keys_export(
        &self,
        vault: &mut Vault,
    ) -> Result<(Zeroizing<Vec<u8>>, usize), String> {
        export_bin(&self.group_key_sealed_rows()?, vault)
    }
}

/// Alle lesbaren Schlüssel als Inhalt von `group_keys.bin` für ein
/// verschlüsseltes Backup (nur im Arbeitsspeicher; leer, wenn es keine
/// Schlüssel gibt). Zweiter Wert: Zahl der Schlüssel, die dieser Tresor
/// nicht öffnen kann und die darum im Backup fehlen.
pub fn export_bin(
    rows: &[NamedRow],
    vault: &mut Vault,
) -> Result<(Zeroizing<Vec<u8>>, usize), String> {
    if rows.is_empty() {
        return Ok((Zeroizing::new(Vec::new()), 0));
    }
    if !vault.available() {
        return Err(MSG_NO_VAULT.into());
    }
    // Vorab reservieren: ein Wachsen des Puffers ließe Klartextkopien im Heap zurück.
    let mut records = Zeroizing::new(Vec::with_capacity(rows.len() * (5 + 64 + 32)));
    let mut n: u16 = 0;
    let mut skipped = 0;
    for (id, name, sealed) in rows {
        let key = to_id(id)
            .filter(|id| row_readable(vault, id, sealed))
            .and_then(|_| vault.open_local(sealed).ok());
        // Nur Einträge schreiben, die der Leser auch annimmt (zulässiger Name,
        // höchstens MAX_BIN_KEYS): ein Backup muss immer einspielbar bleiben.
        let name = check_name(name).ok();
        match (key, name) {
            (Some(k), Some(name)) if k.len() == 32 && usize::from(n) < MAX_BIN_KEYS => {
                records.extend_from_slice(id);
                records.push(name.len() as u8);
                records.extend_from_slice(name.as_bytes());
                records.extend_from_slice(&k);
                n += 1;
            }
            _ => skipped += 1,
        }
    }
    if n == 0 {
        return Ok((Zeroizing::new(Vec::new()), skipped));
    }
    let mut out = Zeroizing::new(Vec::with_capacity(BIN_MAGIC.len() + 2 + records.len()));
    out.extend_from_slice(BIN_MAGIC);
    out.extend_from_slice(&n.to_be_bytes());
    out.extend_from_slice(&records);
    Ok((out, skipped))
}

/// Liest `group_keys.bin`: `"HTGK1"`, Anzahl (u16 BE), je Schlüssel
/// Kennung (4) ‖ Namenslänge (1) ‖ Name ‖ Schlüssel (32). Streng geprüft
/// (Kennung muss zum Schlüssel passen, Name zulässig, keine Reste).
pub fn parse_group_keys_bin(data: &[u8]) -> Result<Vec<GroupKey>, String> {
    const BAD: &str = "Gruppenschlüssel in der Sicherung ungültig";
    let rest = data
        .strip_prefix(BIN_MAGIC)
        .ok_or_else(|| BAD.to_string())?;
    if rest.len() < 2 {
        return Err(BAD.into());
    }
    let n = u16::from_be_bytes([rest[0], rest[1]]) as usize;
    if n > MAX_BIN_KEYS {
        return Err(BAD.into());
    }
    let mut rest = &rest[2..];
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        if rest.len() < 5 {
            return Err(BAD.into());
        }
        let id = [rest[0], rest[1], rest[2], rest[3]];
        let nl = rest[4] as usize;
        if rest.len() < 5 + nl + 32 {
            return Err(BAD.into());
        }
        let name = std::str::from_utf8(&rest[5..5 + nl]).map_err(|_| BAD.to_string())?;
        let name = check_name(name).map_err(|_| BAD.to_string())?;
        let mut key = Zeroizing::new([0u8; 32]);
        key.copy_from_slice(&rest[5 + nl..5 + nl + 32]);
        if group_id(&key) != id {
            return Err(BAD.into());
        }
        out.push(GroupKey { name, key });
        rest = &rest[5 + nl + 32..];
    }
    if !rest.is_empty() {
        return Err(BAD.into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::{KeyProtector, UnprotectError};
    use rusqlite::Connection;
    use std::path::Path;

    struct XorProtector;
    impl KeyProtector for XorProtector {
        fn protect(&self, key: &[u8]) -> Result<Vec<u8>, String> {
            let mut v = b"XOR:".to_vec();
            v.extend(key.iter().map(|b| b ^ 0x5A));
            Ok(v)
        }
        fn unprotect(&self, blob: &[u8]) -> Result<Zeroizing<Vec<u8>>, UnprotectError> {
            let rest = blob.strip_prefix(b"XOR:").ok_or(UnprotectError::Invalid)?;
            Ok(Zeroizing::new(rest.iter().map(|b| b ^ 0x5A).collect()))
        }
    }

    struct NoProtector;
    impl KeyProtector for NoProtector {
        fn protect(&self, _: &[u8]) -> Result<Vec<u8>, String> {
            Err("nicht verfügbar".into())
        }
        fn unprotect(&self, _: &[u8]) -> Result<Zeroizing<Vec<u8>>, UnprotectError> {
            Err(UnprotectError::Invalid)
        }
        fn available(&self) -> bool {
            false
        }
    }

    fn vault(dir: &Path) -> Vault {
        Vault::new(dir.to_path_buf(), Box::new(XorProtector))
    }

    #[test]
    fn add_list_get_remove() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        let s = Store::open_memory().unwrap();
        let g = GroupKey::generate("Notfunk").unwrap();
        let id = s.group_key_add(&mut v, &g, 100).unwrap();
        assert_eq!(id, g.id());
        assert_eq!(
            s.group_key_list().unwrap(),
            vec![GroupKeyInfo {
                id,
                name: "Notfunk".into(),
                created_ms: 100,
                readable: None
            }]
        );
        assert_eq!(
            s.group_key_list_checked(&mut v).unwrap()[0].readable,
            Some(true)
        );
        assert_eq!(s.group_key_ids().unwrap(), vec![id]);
        let back = s.group_key_get(&mut v, &id).unwrap().unwrap();
        assert_eq!(back.name, "Notfunk");
        assert_eq!(back.key.as_ref(), g.key.as_ref());
        assert!(s.group_key_get(&mut v, &[1, 2, 3, 4]).unwrap().is_none());
        // Doppelte Kennung: „schon vorhanden“, Bestand unverändert.
        let dup = GroupKey {
            name: "Anders".into(),
            key: g.key.clone(),
        };
        assert_eq!(
            s.group_key_add(&mut v, &dup, 200).err().as_deref(),
            Some(MSG_EXISTS)
        );
        assert_eq!(s.group_key_list().unwrap()[0].name, "Notfunk");
        s.group_key_remove(&id).unwrap();
        s.group_key_remove(&id).unwrap();
        assert!(s.group_key_list().unwrap().is_empty());
    }

    #[test]
    fn group_key_sealed_at_rest() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        let p = d.path().join("h.db");
        let s = Store::open(&p).unwrap();
        let g = GroupKey::generate("Geheim").unwrap();
        s.group_key_add(&mut v, &g, 1).unwrap();
        let blob: Vec<u8> = s
            .conn
            .query_row("SELECT key FROM group_keys", [], |r| r.get(0))
            .unwrap();
        assert_ne!(blob.as_slice(), g.key.as_slice());
        assert!(blob.len() > 32);
        // Auch in der Datei (WAL eingeschlossen) kein Klartext-Schlüssel.
        drop(s);
        let mut raw = std::fs::read(&p).unwrap();
        if let Ok(w) = std::fs::read(d.path().join("h.db-wal")) {
            raw.extend(w);
        }
        assert!(!raw.windows(32).any(|w| w == g.key.as_slice()));
    }

    #[test]
    fn unavailable_vault_lists_names_but_fails_use() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        let s = Store::open_memory().unwrap();
        let g = GroupKey::generate("Team").unwrap();
        let id = s.group_key_add(&mut v, &g, 1).unwrap();
        let mut none = Vault::new(d.path().join("x"), Box::new(NoProtector));
        assert_eq!(s.group_key_list().unwrap()[0].name, "Team");
        assert_eq!(
            s.group_key_list_checked(&mut none).unwrap()[0].readable,
            None
        );
        let e = s.group_key_get(&mut none, &id).err().unwrap();
        assert!(e.contains("Passwortspeicher"), "{e}");
        assert!(s
            .group_key_add(&mut none, &GroupKey::generate("Neu").unwrap(), 2)
            .is_err());
        // Export mit nicht nutzbarem Tresor: Fehler, nichts wird still weggelassen.
        assert!(s.group_keys_export(&mut none).is_err());
        // Anderer Tresor-Schlüssel: nicht lesbar, aber Fehlermeldung statt Absturz.
        let mut other = vault(&d.path().join("other"));
        assert!(s.group_key_get(&mut other, &id).is_err());
    }

    #[test]
    fn swapped_row_is_rejected() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        let s = Store::open_memory().unwrap();
        let a = GroupKey::generate("A").unwrap();
        let b = GroupKey::generate("B").unwrap();
        s.group_key_add(&mut v, &a, 1).unwrap();
        s.group_key_add(&mut v, &b, 2).unwrap();
        // Zeilen von A und B vertauschen: Schlüssel passt nicht zur Kennung.
        s.conn
            .execute(
                "UPDATE group_keys SET key = (SELECT key FROM group_keys WHERE name = 'B') \
                 WHERE name = 'A'",
                [],
            )
            .unwrap();
        assert!(s.group_key_get(&mut v, &a.id()).is_err());
        assert!(s.group_key_get(&mut v, &b.id()).unwrap().is_some());
        let l = s.group_key_list_checked(&mut v).unwrap();
        assert_eq!(l[0].readable, Some(false));
        assert_eq!(l[1].readable, Some(true));
    }

    #[test]
    fn existing_db_without_table_gets_it() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("h.db");
        {
            let s = Store::open(&p).unwrap();
            drop(s);
            Connection::open(&p)
                .unwrap()
                .execute_batch("DROP TABLE group_keys;")
                .unwrap();
        }
        let s = Store::open(&p).unwrap();
        assert!(s.group_key_list().unwrap().is_empty());
        assert_eq!(s.schema_version().unwrap(), super::super::SCHEMA_VERSION);
    }

    #[test]
    fn foreign_sealed_row_is_unreadable_and_replaced_by_reimport() {
        let d = tempfile::tempdir().unwrap();
        let mut va = vault(&d.path().join("a"));
        let mut vb = vault(&d.path().join("b"));
        let a = Store::open_memory().unwrap();
        let g = GroupKey::generate("Reise").unwrap();
        a.group_key_add(&mut va, &g, 1).unwrap();
        // Zeile (von Rechner A versiegelt) landet bei Rechner B.
        let b = Store::open_memory().unwrap();
        let (id, sealed) = a.group_key_rows().unwrap().remove(0);
        b.conn
            .execute(
                "INSERT INTO group_keys (id, name, key, created_ms) VALUES (?1, 'Reise', ?2, 1)",
                params![id, sealed],
            )
            .unwrap();
        assert_eq!(
            b.group_key_list_checked(&mut vb).unwrap()[0].readable,
            Some(false)
        );
        assert!(b.group_key_get(&mut vb, &g.id()).is_err());
        // Erneutes Einlesen ersetzt die unlesbare Zeile statt „schon vorhanden“.
        b.group_key_add(&mut vb, &g, 5).unwrap();
        assert_eq!(b.group_key_list().unwrap().len(), 1);
        assert_eq!(
            b.group_key_get(&mut vb, &g.id())
                .unwrap()
                .unwrap()
                .key
                .as_ref(),
            g.key.as_ref()
        );
        // Danach ist sie lesbar: ein weiteres Einlesen meldet „schon vorhanden“.
        assert!(b.group_key_add(&mut vb, &g, 6).is_err());
    }

    #[test]
    fn bin_roundtrip_and_strict_parser() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        let s = Store::open_memory().unwrap();
        // Ohne Schlüssel: leerer Eintrag.
        let (bin, skipped) = s.group_keys_export(&mut v).unwrap();
        assert!(bin.is_empty() && skipped == 0);
        let a = GroupKey::generate("Süd").unwrap();
        let b = GroupKey::generate("Nord").unwrap();
        s.group_key_add(&mut v, &a, 1).unwrap();
        s.group_key_add(&mut v, &b, 2).unwrap();
        let (bin, skipped) = s.group_keys_export(&mut v).unwrap();
        assert_eq!(skipped, 0);
        let keys = parse_group_keys_bin(&bin).unwrap();
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0].name, "Süd");
        assert_eq!(keys[0].key.as_ref(), a.key.as_ref());
        // Fehlerfälle: abgeschnitten, Rest, falsche Kennung, falscher Kopf.
        for n in [0, 3, 6, bin.len() - 1] {
            assert!(parse_group_keys_bin(&bin[..n]).is_err(), "{n}");
        }
        let mut more = bin.to_vec();
        more.push(0);
        assert!(parse_group_keys_bin(&more).is_err());
        let mut bad = bin.to_vec();
        bad[8] ^= 1; // erste Kennung
        assert!(parse_group_keys_bin(&bad).is_err());
        let mut bad = bin.to_vec();
        bad[0] = b'X';
        assert!(parse_group_keys_bin(&bad).is_err());
        // Fremd versiegelte Zeile fehlt im Export und wird gezählt.
        let mut other = vault(&d.path().join("o"));
        let (id, sealed) = s.group_key_rows().unwrap().remove(0);
        let t = Store::open_memory().unwrap();
        t.conn
            .execute(
                "INSERT INTO group_keys (id, name, key, created_ms) VALUES (?1, 'X', ?2, 1)",
                params![id, sealed],
            )
            .unwrap();
        let (bin, skipped) = t.group_keys_export(&mut other).unwrap();
        assert!(bin.is_empty());
        assert_eq!(skipped, 1);
    }

    #[test]
    fn export_skips_rows_the_parser_would_reject() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        let s = Store::open_memory().unwrap();
        let good = GroupKey::generate("Gut").unwrap();
        s.group_key_add(&mut v, &good, 1).unwrap();
        // Zeile mit unsichtbarem Zeichen im Namen (direkt eingefügt).
        let bad = GroupKey::generate("Schlecht").unwrap();
        s.group_key_add(&mut v, &bad, 2).unwrap();
        s.conn
            .execute(
                "UPDATE group_keys SET name = 'a\u{202E}b' WHERE id = ?1",
                [bad.id().as_slice()],
            )
            .unwrap();
        let (bin, skipped) = s.group_keys_export(&mut v).unwrap();
        assert_eq!(skipped, 1);
        let keys = parse_group_keys_bin(&bin).unwrap();
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].name, "Gut");
    }

    #[test]
    fn export_is_capped_at_max_bin_keys_and_stays_parsable() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        let rows: Vec<NamedRow> = (0..MAX_BIN_KEYS + 3)
            .map(|i| {
                // Je Zeile ein eigener Schlüssel, damit der Parser die Kennung bestätigt.
                let mut k = [0u8; 32];
                k[..2].copy_from_slice(&(i as u16).to_be_bytes());
                (
                    group_id(&k).to_vec(),
                    format!("G{i}"),
                    v.seal_local(&k).unwrap(),
                )
            })
            .collect();
        let (bin, skipped) = export_bin(&rows, &mut v).unwrap();
        assert_eq!(skipped, 3);
        assert_eq!(parse_group_keys_bin(&bin).unwrap().len(), MAX_BIN_KEYS);
    }

    #[test]
    fn plan_import_local_readable_wins() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        let s = Store::open_memory().unwrap();
        let g = GroupKey::generate("Lokal").unwrap();
        s.group_key_add(&mut v, &g, 1).unwrap();
        let same = GroupKey {
            name: "Fremd".into(),
            key: g.key.clone(),
        };
        let new = GroupKey::generate("Neu").unwrap();
        let plan = plan_import(&s.group_key_rows().unwrap(), &mut v, &[same, new]).unwrap();
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].name, "Neu");
    }
}
