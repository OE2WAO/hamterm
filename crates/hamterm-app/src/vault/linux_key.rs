//! Schlüsselschutz unter Linux: System-Schlüsselbund (Secret Service) oder
//! Schlüsseldatei.
//!
//! Die Formatlogik (Präfixe, Wahl des Wegs, Fehlerzuordnung) ist
//! plattformunabhängig und hinter [`SecretStore`] getrennt vom echten
//! Schlüsselbund; nur [`KeyringStore`] ist unter Linux eingebunden.
//!
//! Inhalt von `vault.key`:
//! - Schlüsselbund: `HTKR1` + 16 Byte Kennung (Konto = Kennung als Hex),
//! - Schlüsseldatei: `HTKF1` + 32 Byte Schlüssel.

use rand::RngCore;
use zeroize::Zeroizing;

use super::{KeyProtector, UnprotectError};

const PREFIX_KEYRING: &[u8; 5] = b"HTKR1";
const PREFIX_FILE: &[u8; 5] = b"HTKF1";
const ID_LEN: usize = 16;
const KEY_LEN: usize = 32;

/// Fehler des Schlüsselbunds (kein Dienst, gesperrt, abgelehnt …).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    Unavailable(String),
}

/// Ablage einzelner Geheimnisse (Secret Service); austauschbar für Tests.
pub trait SecretStore: Send + Sync {
    /// `Ok(None)`, wenn es den Eintrag nicht gibt.
    fn get(&self, account: &str) -> Result<Option<Zeroizing<Vec<u8>>>, StoreError>;
    fn set(&self, account: &str, secret: &[u8]) -> Result<(), StoreError>;
    /// Ein fehlender Eintrag ist kein Fehler.
    fn delete(&self, account: &str) -> Result<(), StoreError>;
}

/// Schlüsselschutz mit Schlüsselbund und Schlüsseldatei als Rückfall.
pub struct LinuxProtector {
    /// `None`: kein Schlüsselbund (immer Schlüsseldatei).
    store: Option<Box<dyn SecretStore>>,
}

impl LinuxProtector {
    pub fn new(store: Option<Box<dyn SecretStore>>) -> LinuxProtector {
        LinuxProtector { store }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Schlüsselbund-Kennung aus einem `HTKR1`-Blob, `None` bei falschem Aufbau.
fn keyring_account(blob: &[u8]) -> Option<String> {
    let id = blob.strip_prefix(PREFIX_KEYRING.as_slice())?;
    (id.len() == ID_LEN).then(|| hex(id))
}

impl KeyProtector for LinuxProtector {
    fn protect(&self, key: &[u8]) -> Result<Vec<u8>, String> {
        if let Some(store) = &self.store {
            let mut id = [0u8; ID_LEN];
            rand::rngs::OsRng.fill_bytes(&mut id);
            // Scheitert der Schlüsselbund, geht es mit der Schlüsseldatei weiter.
            if store.set(&hex(&id), key).is_ok() {
                let mut blob = PREFIX_KEYRING.to_vec();
                blob.extend_from_slice(&id);
                return Ok(blob);
            }
        }
        if key.len() != KEY_LEN {
            return Err("Schlüssel konnte nicht geschützt werden".to_string());
        }
        let mut blob = PREFIX_FILE.to_vec();
        blob.extend_from_slice(key);
        Ok(blob)
    }

    fn unprotect(&self, blob: &[u8]) -> Result<Zeroizing<Vec<u8>>, UnprotectError> {
        if let Some(key) = blob.strip_prefix(PREFIX_FILE.as_slice()) {
            return if key.len() == KEY_LEN {
                Ok(Zeroizing::new(key.to_vec()))
            } else {
                Err(UnprotectError::Invalid)
            };
        }
        let account = keyring_account(blob).ok_or(UnprotectError::Invalid)?;
        let Some(store) = &self.store else {
            return Err(UnprotectError::Invalid);
        };
        match store.get(&account) {
            Ok(Some(key)) => Ok(key),
            Ok(None) => Err(UnprotectError::Invalid),
            Err(StoreError::Unavailable(e)) => Err(UnprotectError::Transient(e)),
        }
    }

    fn may_prompt(&self, blob: &[u8]) -> bool {
        // Nur der Schlüsselbund kann eine Entsperr-Abfrage auslösen.
        self.store.is_some() && blob.starts_with(PREFIX_KEYRING.as_slice())
    }

    fn forget(&self, blob: &[u8]) {
        if let (Some(store), Some(account)) = (&self.store, keyring_account(blob)) {
            if let Err(StoreError::Unavailable(e)) = store.delete(&account) {
                tracing::warn!("Schlüsselbund-Eintrag nicht gelöscht: {e}");
            }
        }
    }
}

/// Dünner Adapter auf den Secret Service des Systems.
#[cfg(all(unix, not(target_os = "macos")))]
pub struct KeyringStore;

#[cfg(all(unix, not(target_os = "macos")))]
const KEYRING_SERVICE: &str = "org.hamterm.app";

#[cfg(all(unix, not(target_os = "macos")))]
fn entry(account: &str) -> Result<keyring::Entry, StoreError> {
    keyring::Entry::new(KEYRING_SERVICE, account)
        .map_err(|e| StoreError::Unavailable(e.to_string()))
}

#[cfg(all(unix, not(target_os = "macos")))]
impl SecretStore for KeyringStore {
    fn get(&self, account: &str) -> Result<Option<Zeroizing<Vec<u8>>>, StoreError> {
        match entry(account)?.get_secret() {
            Ok(secret) => Ok(Some(Zeroizing::new(secret))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(StoreError::Unavailable(e.to_string())),
        }
    }

    fn set(&self, account: &str, secret: &[u8]) -> Result<(), StoreError> {
        entry(account)?
            .set_secret(secret)
            .map_err(|e| StoreError::Unavailable(e.to_string()))
    }

    fn delete(&self, account: &str) -> Result<(), StoreError> {
        match entry(account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(StoreError::Unavailable(e.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    /// Speicher-Doppel mit Schaltern „nicht verfügbar“.
    #[derive(Clone, Default)]
    struct MemStore {
        map: Arc<Mutex<HashMap<String, Vec<u8>>>>,
        fail_get: Arc<AtomicBool>,
        fail_set: Arc<AtomicBool>,
        fail_delete: Arc<AtomicBool>,
    }

    fn down() -> StoreError {
        StoreError::Unavailable("gesperrt".into())
    }

    impl SecretStore for MemStore {
        fn get(&self, account: &str) -> Result<Option<Zeroizing<Vec<u8>>>, StoreError> {
            if self.fail_get.load(Ordering::SeqCst) {
                return Err(down());
            }
            Ok(self
                .map
                .lock()
                .unwrap()
                .get(account)
                .map(|v| Zeroizing::new(v.clone())))
        }
        fn set(&self, account: &str, secret: &[u8]) -> Result<(), StoreError> {
            if self.fail_set.load(Ordering::SeqCst) {
                return Err(down());
            }
            self.map
                .lock()
                .unwrap()
                .insert(account.to_string(), secret.to_vec());
            Ok(())
        }
        fn delete(&self, account: &str) -> Result<(), StoreError> {
            if self.fail_delete.load(Ordering::SeqCst) {
                return Err(down());
            }
            self.map.lock().unwrap().remove(account);
            Ok(())
        }
    }

    fn protector(store: &MemStore) -> LinuxProtector {
        LinuxProtector::new(Some(Box::new(store.clone())))
    }

    const KEY: [u8; 32] = [9u8; 32];

    #[test]
    fn protect_uses_keyring_when_available() {
        let store = MemStore::default();
        let p = protector(&store);
        let blob = p.protect(&KEY).unwrap();
        assert!(blob.starts_with(b"HTKR1"));
        assert_eq!(blob.len(), 5 + 16);
        let account = hex(&blob[5..]);
        assert_eq!(account.len(), 32);
        assert_eq!(store.map.lock().unwrap().get(&account).unwrap(), &KEY);
        assert_eq!(p.unprotect(&blob).unwrap().as_slice(), &KEY);
    }

    #[test]
    fn protect_falls_back_to_file_when_keyring_fails() {
        let store = MemStore::default();
        store.fail_set.store(true, Ordering::SeqCst);
        let p = protector(&store);
        let blob = p.protect(&KEY).unwrap();
        assert!(blob.starts_with(b"HTKF1"));
        assert_eq!(&blob[5..], &KEY);
        assert_eq!(blob.len(), 5 + 32);
        assert!(store.map.lock().unwrap().is_empty());
        assert_eq!(p.unprotect(&blob).unwrap().as_slice(), &KEY);
    }

    #[test]
    fn protect_without_store_uses_file() {
        let p = LinuxProtector::new(None);
        let blob = p.protect(&KEY).unwrap();
        assert!(blob.starts_with(b"HTKF1"));
        assert_eq!(p.unprotect(&blob).unwrap().as_slice(), &KEY);
    }

    #[test]
    fn locked_keyring_is_transient() {
        let store = MemStore::default();
        let p = protector(&store);
        let blob = p.protect(&KEY).unwrap();
        store.fail_get.store(true, Ordering::SeqCst);
        assert!(matches!(
            p.unprotect(&blob),
            Err(UnprotectError::Transient(_))
        ));
        // Nach dem Entsperren geht es wieder.
        store.fail_get.store(false, Ordering::SeqCst);
        assert_eq!(p.unprotect(&blob).unwrap().as_slice(), &KEY);
    }

    #[test]
    fn missing_entry_is_invalid() {
        let store = MemStore::default();
        let p = protector(&store);
        let blob = p.protect(&KEY).unwrap();
        store.map.lock().unwrap().clear();
        assert_eq!(p.unprotect(&blob).unwrap_err(), UnprotectError::Invalid);
    }

    #[test]
    fn unknown_prefix_or_bad_length_is_invalid() {
        let store = MemStore::default();
        let p = protector(&store);
        let short_file = [b"HTKF1".as_slice(), &[1u8; 31]].concat();
        let long_file = [b"HTKF1".as_slice(), &[1u8; 33]].concat();
        let short_ring = [b"HTKR1".as_slice(), &[1u8; 15]].concat();
        let long_ring = [b"HTKR1".as_slice(), &[1u8; 17]].concat();
        for blob in [
            b"XYZ".as_slice(),
            b"",
            &short_file,
            &long_file,
            &short_ring,
            &long_ring,
        ] {
            assert_eq!(p.unprotect(blob).unwrap_err(), UnprotectError::Invalid);
        }
    }

    #[test]
    fn file_key_works_without_store() {
        let blob = [b"HTKF1".as_slice(), &KEY].concat();
        let p = LinuxProtector::new(None);
        assert_eq!(p.unprotect(&blob).unwrap().as_slice(), &KEY);
    }

    #[test]
    fn keyring_blob_without_store_is_invalid() {
        let blob = [b"HTKR1".as_slice(), &[1u8; 16]].concat();
        let p = LinuxProtector::new(None);
        assert_eq!(p.unprotect(&blob).unwrap_err(), UnprotectError::Invalid);
    }

    #[test]
    fn existing_file_key_stays_when_keyring_appears() {
        // Ein einmal gewählter Weg bleibt: ein HTKF1-Blob bleibt ohne Zugriff
        // auf den Schlüsselbund lesbar.
        let blob = [b"HTKF1".as_slice(), &KEY].concat();
        let store = MemStore::default();
        store.fail_get.store(true, Ordering::SeqCst);
        assert_eq!(protector(&store).unprotect(&blob).unwrap().as_slice(), &KEY);
    }

    #[test]
    fn forget_deletes_entry() {
        let store = MemStore::default();
        let p = protector(&store);
        let blob = p.protect(&KEY).unwrap();
        assert_eq!(store.map.lock().unwrap().len(), 1);
        p.forget(&blob);
        assert!(store.map.lock().unwrap().is_empty());
    }

    #[test]
    fn forget_ignores_errors() {
        let store = MemStore::default();
        let p = protector(&store);
        let blob = p.protect(&KEY).unwrap();
        store.fail_delete.store(true, Ordering::SeqCst);
        p.forget(&blob);
        assert_eq!(store.map.lock().unwrap().len(), 1);
        // Auch Datei-Blobs, kaputte Blobs und fehlender Speicher: kein Absturz.
        p.forget(&[b"HTKF1".as_slice(), &KEY].concat());
        p.forget(b"XYZ");
        LinuxProtector::new(None).forget(&blob);
    }

    #[test]
    fn may_prompt_only_for_keyring_blobs() {
        let store = MemStore::default();
        let p = protector(&store);
        let ring = p.protect(&KEY).unwrap();
        assert!(p.may_prompt(&ring));
        assert!(!p.may_prompt(&[b"HTKF1".as_slice(), &KEY].concat()));
        assert!(!LinuxProtector::new(None).may_prompt(&ring));
    }

    #[test]
    fn available_is_true() {
        assert!(LinuxProtector::new(None).available());
        assert!(protector(&MemStore::default()).available());
    }
}
