//! Verschlüsselter Passwort-Tresor (`vault.dat` + `vault.key`).
//!
//! Inhalt: JSON, verschlüsselt mit XChaCha20-Poly1305 und einem zufälligen
//! 256-bit-Schlüssel. Der Schlüssel liegt über einen [`KeyProtector`]
//! geschützt in `vault.key` (Windows: DPAPI). Klartexte werden beim
//! Freigeben genullt. Passwörter tauchen nie in Debug-Ausgaben oder
//! Fehlermeldungen auf.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hamterm_ax25::Callsign;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

pub mod linux_key;

pub const VAULT_FILE: &str = "vault.dat";
pub const KEY_FILE: &str = "vault.key";

const MAGIC: &[u8; 8] = b"HTVAULT1";
const NONCE_LEN: usize = 24;
const KEY_LEN: usize = 32;

const MSG_UNREADABLE: &str = "Passwortspeicher nicht lesbar (anderer Benutzer, anderer Rechner oder beschädigt). Er kann im Stationsformular zurückgesetzt werden.";
/// Schlüsselbund gesperrt o. Ä.: kein Hinweis aufs Zurücksetzen.
pub const MSG_TRANSIENT: &str =
    "Schlüsselbund gesperrt oder nicht erreichbar. Bitte entsperren und erneut versuchen.";
#[cfg(not(any(windows, all(unix, not(target_os = "macos")))))]
const MSG_UNAVAILABLE: &str = "Passwortspeicher auf diesem System noch nicht verfügbar";
const MSG_WRITE: &str = "Passwortspeicher nicht schreibbar";
/// Lesefehler der Datei (gesperrt, Virenscanner, Netzlaufwerk): kein Hinweis
/// aufs Zurücksetzen, der nächste Zugriff liest neu.
pub const MSG_IO: &str = "Passwortspeicher vorübergehend nicht lesbar (Datei gesperrt oder nicht erreichbar). Bitte später erneut versuchen.";

/// Ob eine Fehlermeldung des Tresors vorübergehend ist (Schlüsselbund gesperrt,
/// Datei nicht lesbar): dann hilft Warten, nicht Zurücksetzen.
pub fn is_transient_error(msg: &str) -> bool {
    msg == MSG_TRANSIENT || msg.starts_with("Passwortspeicher vorübergehend nicht lesbar")
}

/// Warum der Tresor nicht geladen werden konnte.
enum ReadError {
    /// Dateizugriff gescheitert: später erneut versuchen.
    Io(std::io::Error),
    /// Schlüsselbund vorübergehend gesperrt oder nicht erreichbar: später
    /// erneut versuchen.
    Transient,
    /// Inhalt oder Schlüssel unbrauchbar: bleibt so bis zum Zurücksetzen.
    Unreadable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SecretKind {
    Login,
    Sysop,
    /// TCP-Passwort für Mail (Schlüssel = Mail-Benutzer).
    Mail,
    /// Passwort des Winlink-Kontos (Schlüssel = eigenes Grundrufzeichen).
    Winlink,
    /// APRS-Passcode (Schlüssel = eigenes Grundrufzeichen ohne SSID).
    Aprs,
    /// Eigener Stationsschlüssel (Schlüssel = eigenes Rufzeichen ohne SSID,
    /// Wert im Format von `crate::keys`). Nie über die Oberfläche
    /// (de)serialisierbar: kein Auslesen über `reveal_station_secret`.
    #[serde(skip)]
    StationKey,
    /// Liste aller früheren eigenen Stationsschlüssel (Mail entschlüsseln).
    #[serde(skip)]
    StationKeyOld,
}

/// Warum der Schlüssel nicht entschützt werden konnte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnprotectError {
    /// Vorübergehend (z. B. Schlüsselbund gesperrt oder nicht erreichbar):
    /// der nächste Zugriff versucht es erneut.
    Transient(String),
    /// Dauerhaft unbrauchbar (falscher Benutzer, Eintrag fehlt, beschädigt).
    Invalid,
}

/// Schützt den Tresor-Schlüssel (z. B. an den Windows-Benutzer gebunden).
pub trait KeyProtector: Send + Sync {
    fn protect(&self, key: &[u8]) -> Result<Vec<u8>, String>;
    fn unprotect(&self, blob: &[u8]) -> Result<Zeroizing<Vec<u8>>, UnprotectError>;
    /// Räumt zu einem nicht mehr gebrauchten Blob auf (z. B. Schlüsselbund-
    /// Eintrag löschen). Bestmöglich: Fehler werden verschluckt.
    fn forget(&self, _blob: &[u8]) {}
    /// Ob der Schutz auf diesem System nutzbar ist.
    fn available(&self) -> bool {
        true
    }
    /// Ob `unprotect` für diesen Blob auf eine Benutzereingabe (Entsperr-
    /// Abfrage) warten könnte; solche Aufrufe gehören nie in die Engine.
    fn may_prompt(&self, _blob: &[u8]) -> bool {
        false
    }
}

/// Schlüsselschutz des laufenden Systems.
pub fn system_protector() -> Box<dyn KeyProtector> {
    #[cfg(windows)]
    {
        Box::new(dpapi::Dpapi)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Box::new(linux_key::LinuxProtector::new(Some(Box::new(
            linux_key::KeyringStore,
        ))))
    }
    #[cfg(not(any(windows, all(unix, not(target_os = "macos")))))]
    {
        Box::new(Unavailable)
    }
}

#[cfg(not(any(windows, all(unix, not(target_os = "macos")))))]
struct Unavailable;

#[cfg(not(any(windows, all(unix, not(target_os = "macos")))))]
impl KeyProtector for Unavailable {
    fn protect(&self, _key: &[u8]) -> Result<Vec<u8>, String> {
        Err(MSG_UNAVAILABLE.to_string())
    }
    fn unprotect(&self, _blob: &[u8]) -> Result<Zeroizing<Vec<u8>>, UnprotectError> {
        Err(UnprotectError::Invalid)
    }
    fn available(&self) -> bool {
        false
    }
}

#[cfg(windows)]
mod dpapi {
    use super::{KeyProtector, UnprotectError, Zeroizing};
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    pub struct Dpapi;

    fn blob(data: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr() as *mut u8,
        }
    }

    /// Kopiert den von Windows gelieferten Puffer, nullt und gibt ihn frei.
    fn take(out: CRYPT_INTEGER_BLOB) -> Zeroizing<Vec<u8>> {
        // SAFETY: Windows liefert einen gültigen, mit LocalFree freizugebenden
        // Puffer der Länge cbData.
        unsafe {
            let slice = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
            let v = Zeroizing::new(slice.to_vec());
            slice.fill(0);
            LocalFree(out.pbData as _);
            v
        }
    }

    impl KeyProtector for Dpapi {
        fn protect(&self, key: &[u8]) -> Result<Vec<u8>, String> {
            let input = blob(key);
            let mut out = CRYPT_INTEGER_BLOB {
                cbData: 0,
                pbData: null_mut(),
            };
            // SAFETY: Zeiger verweisen auf lebende Daten; die Ausgabe wird in take() freigegeben.
            let ok = unsafe {
                CryptProtectData(
                    &input,
                    null(),
                    null(),
                    null(),
                    null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut out,
                )
            };
            if ok == 0 {
                return Err("Schlüssel konnte nicht geschützt werden".to_string());
            }
            Ok(take(out).to_vec())
        }

        fn unprotect(&self, data: &[u8]) -> Result<Zeroizing<Vec<u8>>, UnprotectError> {
            let input = blob(data);
            let mut out = CRYPT_INTEGER_BLOB {
                cbData: 0,
                pbData: null_mut(),
            };
            // SAFETY: wie bei protect.
            let ok = unsafe {
                CryptUnprotectData(
                    &input,
                    null_mut(),
                    null(),
                    null(),
                    null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut out,
                )
            };
            if ok == 0 {
                return Err(UnprotectError::Invalid);
            }
            Ok(take(out))
        }
    }
}

/// Geheimnisse eines Rufzeichens (Login, SysOp, Mail, eigener
/// Stationsschlüssel); Werte werden beim Verwerfen genullt.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct StationSecrets {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sysop: Option<String>,
    /// TCP-Passwort für Mail (POP3/SMTP/NNTP).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mail: Option<String>,
    /// Passwort des Winlink-Kontos.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub winlink: Option<String>,
    /// APRS-Passcode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aprs: Option<String>,
    /// Eigener Stationsschlüssel (siehe `crate::keys`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub station_key: Option<String>,
    /// Frühere eigene Stationsschlüssel (siehe `crate::keys`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub station_key_old: Option<String>,
    /// Anmelde-Passwörter an dieser Gegenstelle je eigenem Grundrufzeichen.
    /// `login`/`sysop` oben sind der Stand vor mehreren Rufzeichen (nur noch
    /// zum Übernehmen gelesen, siehe [`Vault::migrate_logins_to`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub logins: BTreeMap<String, OwnLogin>,
}

/// Anmelde-Passwörter (Login, SysOp) für ein eigenes Rufzeichen.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct OwnLogin {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sysop: Option<String>,
}

impl OwnLogin {
    fn slot(&mut self, kind: SecretKind) -> Option<&mut Option<String>> {
        match kind {
            SecretKind::Login => Some(&mut self.login),
            SecretKind::Sysop => Some(&mut self.sysop),
            _ => None,
        }
    }

    fn is_empty(&self) -> bool {
        self.login.is_none() && self.sysop.is_none()
    }
}

impl Drop for OwnLogin {
    fn drop(&mut self) {
        for s in [self.login.as_mut(), self.sysop.as_mut()]
            .into_iter()
            .flatten()
        {
            s.zeroize();
        }
    }
}

const MSG_LOGIN_KIND: &str = "Nur Login- und SysOp-Passwörter gelten je eigenem Rufzeichen";

/// Eigenes Grundrufzeichen (ohne SSID) als Schlüssel in `logins`.
fn own_key(call: &str) -> Result<String, String> {
    Callsign::parse(call.trim())
        .map(|c| c.call)
        .map_err(|_| format!("Ungültiges Rufzeichen: {call}"))
}

impl StationSecrets {
    fn slot(&mut self, kind: SecretKind) -> &mut Option<String> {
        match kind {
            SecretKind::Login => &mut self.login,
            SecretKind::Sysop => &mut self.sysop,
            SecretKind::Mail => &mut self.mail,
            SecretKind::Winlink => &mut self.winlink,
            SecretKind::Aprs => &mut self.aprs,
            SecretKind::StationKey => &mut self.station_key,
            SecretKind::StationKeyOld => &mut self.station_key_old,
        }
    }

    fn value(&self, kind: SecretKind) -> Option<&String> {
        match kind {
            SecretKind::Login => self.login.as_ref(),
            SecretKind::Sysop => self.sysop.as_ref(),
            SecretKind::Mail => self.mail.as_ref(),
            SecretKind::Winlink => self.winlink.as_ref(),
            SecretKind::Aprs => self.aprs.as_ref(),
            SecretKind::StationKey => self.station_key.as_ref(),
            SecretKind::StationKeyOld => self.station_key_old.as_ref(),
        }
    }

    /// Ob außer Login und SysOp noch etwas gespeichert ist (Mail- und
    /// Winlink-Passwort, Stationsschlüssel): das gehört nicht dem
    /// Stationseintrag.
    fn has_own(&self) -> bool {
        self.mail.is_some()
            || self.winlink.is_some()
            || self.aprs.is_some()
            || self.station_key.is_some()
            || self.station_key_old.is_some()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.login.is_none() && self.sysop.is_none() && self.logins.is_empty() && !self.has_own()
    }

    /// Ob Stations-Passwörter (alt oder je eigenem Rufzeichen) gespeichert sind.
    fn has_station_logins(&self) -> bool {
        self.login.is_some() || self.sysop.is_some() || !self.logins.is_empty()
    }
}

/// Passwörter je Rufzeichen.
pub type SecretMap = BTreeMap<String, StationSecrets>;

impl Drop for StationSecrets {
    fn drop(&mut self) {
        if let Some(s) = self.login.as_mut() {
            s.zeroize();
        }
        if let Some(s) = self.sysop.as_mut() {
            s.zeroize();
        }
        if let Some(s) = self.mail.as_mut() {
            s.zeroize();
        }
        if let Some(s) = self.winlink.as_mut() {
            s.zeroize();
        }
        if let Some(s) = self.aprs.as_mut() {
            s.zeroize();
        }
        if let Some(s) = self.station_key.as_mut() {
            s.zeroize();
        }
        if let Some(s) = self.station_key_old.as_mut() {
            s.zeroize();
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Content {
    version: u32,
    secrets: SecretMap,
}

impl Content {
    fn empty() -> Content {
        Content {
            version: 1,
            secrets: BTreeMap::new(),
        }
    }
}

enum State {
    Unloaded,
    Loaded(Content),
    Unreadable,
}

pub struct Vault {
    dir: PathBuf,
    protector: Box<dyn KeyProtector>,
    state: State,
    key: Option<Zeroizing<Vec<u8>>>,
}

impl fmt::Debug for Vault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Vault")
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

fn normalize(call: &str) -> Result<String, String> {
    Callsign::parse(call.trim())
        .map(|c| c.to_string())
        .map_err(|_| format!("Ungültiges Rufzeichen: {call}"))
}

/// Schreibt die Zwischendatei. Unter Unix wird sie gleich mit Rechten 0600
/// angelegt (nie kurz mit weiteren Rechten), eine alte Zwischendatei vorher
/// entfernt, damit deren Rechte nicht übernommen werden.
#[cfg(unix)]
pub(crate) fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let _ = fs::remove_file(path);
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    f.write_all(data)
}

#[cfg(not(unix))]
pub(crate) fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    fs::write(path, data)
}

/// Setzt zu weite Rechte der Schlüsseldatei auf 0600 (Fehler werden ignoriert).
#[cfg(unix)]
fn fix_key_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(meta) = fs::metadata(path) {
        if meta.permissions().mode() & 0o077 != 0 {
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        }
    }
}

#[cfg(not(unix))]
fn fix_key_permissions(_path: &Path) {}

fn write_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    write_private(&tmp, data).map_err(|e| format!("{MSG_WRITE}: {e}"))?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("{MSG_WRITE}: {e}")
    })
}

impl Vault {
    /// Lädt noch nichts; der erste Zugriff liest und entschlüsselt.
    pub fn new(dir: PathBuf, protector: Box<dyn KeyProtector>) -> Vault {
        Vault {
            dir,
            protector,
            state: State::Unloaded,
            key: None,
        }
    }

    fn vault_path(&self) -> PathBuf {
        self.dir.join(VAULT_FILE)
    }

    fn key_path(&self) -> PathBuf {
        self.dir.join(KEY_FILE)
    }

    fn read_vault(&mut self) -> Result<Content, ReadError> {
        use ReadError::{Io, Unreadable};
        // Nur „Datei fehlt“ heißt leerer Tresor; jeder andere Lesefehler ist
        // vorübergehend und darf nie zum Überschreiben führen.
        let data = match fs::read(self.vault_path()) {
            Ok(d) => d,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Content::empty()),
            Err(e) => return Err(Io(e)),
        };
        if self.key.is_none() {
            let blob = match fs::read(self.key_path()) {
                Ok(b) => b,
                // Tresor ohne Schlüssel bleibt unbrauchbar.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(Unreadable),
                Err(e) => return Err(Io(e)),
            };
            self.open_key(&blob)?;
        }
        let key = self.key.as_ref().ok_or(Unreadable)?;
        if data.len() < MAGIC.len() + NONCE_LEN || &data[..8] != MAGIC {
            return Err(Unreadable);
        }
        let cipher = XChaCha20Poly1305::new_from_slice(key).map_err(|_| Unreadable)?;
        let nonce = XNonce::from_slice(&data[8..8 + NONCE_LEN]);
        let plain = cipher
            .decrypt(nonce, &data[8 + NONCE_LEN..])
            .map(Zeroizing::new)
            .map_err(|_| Unreadable)?;
        let content: Content = serde_json::from_slice(&plain).map_err(|_| Unreadable)?;
        if content.version != 1 {
            return Err(Unreadable);
        }
        Ok(content)
    }

    /// Entschützt den Inhalt von `vault.key` und merkt sich den Schlüssel.
    fn open_key(&mut self, blob: &[u8]) -> Result<(), ReadError> {
        let key = match self.protector.unprotect(blob) {
            Ok(k) => k,
            Err(UnprotectError::Transient(e)) => {
                tracing::debug!("Schlüsselbund nicht erreichbar: {e}");
                return Err(ReadError::Transient);
            }
            Err(UnprotectError::Invalid) => return Err(ReadError::Unreadable),
        };
        if key.len() != KEY_LEN {
            return Err(ReadError::Unreadable);
        }
        fix_key_permissions(&self.key_path());
        self.key = Some(key);
        Ok(())
    }

    fn content(&mut self) -> Result<&mut Content, String> {
        if matches!(self.state, State::Unloaded) {
            match self.read_vault() {
                Ok(c) => self.state = State::Loaded(c),
                Err(ReadError::Unreadable) => self.state = State::Unreadable,
                // Zustand bleibt `Unloaded`: der nächste Zugriff liest neu.
                Err(ReadError::Io(e)) => return Err(format!("{MSG_IO} ({e})")),
                Err(ReadError::Transient) => return Err(MSG_TRANSIENT.to_string()),
            }
        }
        match &mut self.state {
            State::Loaded(c) => Ok(c),
            _ => Err(MSG_UNREADABLE.to_string()),
        }
    }

    /// Ändert eine Kopie des Inhalts und übernimmt sie erst, wenn sie
    /// gespeichert ist: Speicher und Datei laufen nie auseinander.
    /// `change` liefert `false`, wenn nichts zu tun ist.
    fn update(&mut self, change: impl FnOnce(&mut Content) -> bool) -> Result<(), String> {
        let mut next = self.content()?.clone();
        if !change(&mut next) {
            return Ok(());
        }
        self.save(&next)?;
        self.state = State::Loaded(next);
        Ok(())
    }

    /// Verschlüsselt und schreibt den Inhalt; der Schlüssel entsteht beim ersten Speichern.
    fn save(&mut self, content: &Content) -> Result<(), String> {
        fs::create_dir_all(&self.dir).map_err(|e| format!("{MSG_WRITE}: {e}"))?;
        // Vorhandenen Schlüssel laden (ein vorübergehender Fehler bricht ab);
        // nur ohne `vault.key` entsteht ein neuer.
        self.ensure_key(true)?;
        let plain = Zeroizing::new(serde_json::to_vec(content).map_err(|_| MSG_WRITE.to_string())?);
        let out = self.seal(&plain)?;
        write_atomic(&self.vault_path(), &out)
    }

    /// Verschlüsselt Klartext im Format von `vault.dat` (Magic + Nonce + Chiffrat).
    /// Der Schlüssel muss geladen sein.
    fn seal(&self, plain: &[u8]) -> Result<Vec<u8>, String> {
        let key = self.key.as_ref().expect("Schlüssel vorhanden");
        let cipher = XChaCha20Poly1305::new_from_slice(key).map_err(|_| MSG_WRITE.to_string())?;
        let mut nonce = [0u8; NONCE_LEN];
        rand::rngs::OsRng.fill_bytes(&mut nonce);
        let ct = cipher
            .encrypt(XNonce::from_slice(&nonce), plain)
            .map_err(|_| MSG_WRITE.to_string())?;
        let mut out = Vec::with_capacity(MAGIC.len() + NONCE_LEN + ct.len());
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&ct);
        Ok(out)
    }

    /// Stellt den Schlüssel bereit: vorhandenen laden, sonst (bei `create`) neu anlegen.
    fn ensure_key(&mut self, create: bool) -> Result<(), String> {
        if self.key.is_some() {
            return Ok(());
        }
        match fs::read(self.key_path()) {
            Ok(blob) => self.open_key(&blob).map_err(|e| match e {
                ReadError::Transient => MSG_TRANSIENT.to_string(),
                _ => MSG_UNREADABLE.to_string(),
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if !create {
                    return Err(MSG_UNREADABLE.to_string());
                }
                fs::create_dir_all(&self.dir).map_err(|e| format!("{MSG_WRITE}: {e}"))?;
                let mut k = Zeroizing::new(vec![0u8; KEY_LEN]);
                rand::rngs::OsRng.fill_bytes(&mut k);
                let blob = self.protector.protect(&k)?;
                if let Err(e) = write_atomic(&self.key_path(), &blob) {
                    // Sonst bliebe ein eben angelegter Schlüsselbund-Eintrag verwaist.
                    self.protector.forget(&blob);
                    return Err(e);
                }
                self.key = Some(k);
                Ok(())
            }
            Err(e) => Err(format!("{MSG_IO} ({e})")),
        }
    }

    /// Lädt den Schlüssel vorab, aber nur wenn `vault.key` existiert (legt
    /// nichts an). Eine Entsperr-Abfrage des Schlüsselbunds erscheint so beim
    /// Start und nicht mitten in einer Anmeldung. Ein vorübergehender Fehler
    /// bleibt folgenlos: der nächste Zugriff versucht es erneut.
    pub fn preload(&mut self) -> Result<(), String> {
        if self.key.is_some() || !self.key_path().exists() {
            return Ok(());
        }
        self.ensure_key(false)
    }

    /// Ob der Schlüsselschutz auf diesem System nutzbar ist.
    pub fn available(&self) -> bool {
        self.protector.available()
    }

    /// Alle Passwörter als JSON in der Form von `vault.dat` (für `secrets.json`).
    pub fn export_all(&mut self) -> Result<Zeroizing<String>, String> {
        let c = self.content()?;
        serde_json::to_string(c)
            .map(Zeroizing::new)
            .map_err(|_| "Passwörter konnten nicht exportiert werden".to_string())
    }

    /// Ersetzt den gesamten Inhalt; bei ungültigem JSON bleibt der Tresor unverändert.
    pub fn replace_all(&mut self, json: &str) -> Result<(), String> {
        const BAD: &str = "Passwortdaten ungültig";
        let parsed: Content = serde_json::from_str(json).map_err(|_| BAD.to_string())?;
        if parsed.version != 1 {
            return Err(format!(
                "{BAD} (Version {} nicht unterstützt)",
                parsed.version
            ));
        }
        let mut secrets = SecretMap::new();
        for (call, mut e) in parsed.secrets {
            if call.trim().is_empty() {
                return Err(format!("{BAD} (leeres Rufzeichen)"));
            }
            let call = normalize(&call)?;
            let mut entry = StationSecrets {
                login: e.login.take().filter(|v| !v.is_empty()),
                sysop: e.sysop.take().filter(|v| !v.is_empty()),
                mail: e.mail.take().filter(|v| !v.is_empty()),
                winlink: e.winlink.take().filter(|v| !v.is_empty()),
                aprs: e.aprs.take().filter(|v| !v.is_empty()),
                station_key: e.station_key.take().filter(|v| !v.is_empty()),
                station_key_old: e.station_key_old.take().filter(|v| !v.is_empty()),
                logins: BTreeMap::new(),
            };
            for (own, mut l) in std::mem::take(&mut e.logins) {
                let own = own_key(&own)?;
                let l = OwnLogin {
                    login: l.login.take().filter(|v| !v.is_empty()),
                    sysop: l.sysop.take().filter(|v| !v.is_empty()),
                };
                if !l.is_empty() {
                    entry.logins.insert(own, l);
                }
            }
            if !entry.is_empty() {
                secrets.insert(call, entry);
            }
        }
        self.update(|c| {
            // Eigene Stationsschlüssel gehen beim Einspielen nie verloren
            // (Identität der Station, Mail an frühere Schlüssel).
            for (call, current) in &c.secrets {
                let incoming = secrets.entry(call.clone()).or_default();
                crate::keys::carry_over(current, incoming);
                if incoming.is_empty() {
                    secrets.remove(call);
                }
            }
            c.secrets = secrets;
            true
        })
    }

    /// Versiegelt Klartext mit dem lokalen Tresor-Schlüssel (Format wie `vault.dat`).
    pub fn seal_local(&mut self, plaintext: &[u8]) -> Result<Vec<u8>, String> {
        self.ensure_key(true)?;
        self.seal(plaintext)
    }

    /// Öffnet mit [`Vault::seal_local`] versiegelte Daten.
    pub fn open_local(&mut self, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
        const BAD: &str =
            "Versiegelte Passwortdaten nicht lesbar (anderer Schlüssel oder beschädigt)";
        self.ensure_key(false)?;
        if sealed.len() < MAGIC.len() + NONCE_LEN || &sealed[..MAGIC.len()] != MAGIC {
            return Err(BAD.to_string());
        }
        let key = self.key.as_ref().expect("Schlüssel vorhanden");
        let cipher = XChaCha20Poly1305::new_from_slice(key).map_err(|_| BAD.to_string())?;
        let nonce = XNonce::from_slice(&sealed[MAGIC.len()..MAGIC.len() + NONCE_LEN]);
        cipher
            .decrypt(nonce, &sealed[MAGIC.len() + NONCE_LEN..])
            .map(Zeroizing::new)
            .map_err(|_| BAD.to_string())
    }

    /// Wie [`Vault::open_local`], wartet aber nie auf eine Entsperr-Abfrage
    /// (für die Engine, wie [`Vault::get_without_unlock`]).
    pub fn open_local_without_unlock(
        &mut self,
        sealed: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, String> {
        if self.key.is_none() {
            if let Ok(blob) = fs::read(self.key_path()) {
                if self.protector.may_prompt(&blob) {
                    return Err(MSG_TRANSIENT.to_string());
                }
            }
        }
        self.open_local(sealed)
    }

    pub fn get(
        &mut self,
        call: &str,
        kind: SecretKind,
    ) -> Result<Option<Zeroizing<String>>, String> {
        let call = normalize(call)?;
        let c = self.content()?;
        Ok(c.secrets
            .get(&call)
            .and_then(|e| e.value(kind).cloned())
            .map(Zeroizing::new))
    }

    /// Wie [`Vault::get`], wartet aber nie auf eine Entsperr-Abfrage: ist der
    /// Schlüssel noch nicht geladen und könnte sein Entschützen blockieren,
    /// kommt sofort `MSG_TRANSIENT` (der Aufrufer lädt dann vorab).
    pub fn get_without_unlock(
        &mut self,
        call: &str,
        kind: SecretKind,
    ) -> Result<Option<Zeroizing<String>>, String> {
        if self.key.is_none() && matches!(self.state, State::Unloaded) && self.vault_path().exists()
        {
            if let Ok(blob) = fs::read(self.key_path()) {
                if self.protector.may_prompt(&blob) {
                    return Err(MSG_TRANSIENT.to_string());
                }
            }
        }
        self.get(call, kind)
    }

    /// `None` oder leerer Wert entfernt das Passwort.
    pub fn set(&mut self, call: &str, kind: SecretKind, value: Option<&str>) -> Result<(), String> {
        let call = normalize(call)?;
        let value = value.filter(|v| !v.is_empty());
        self.update(|c| {
            if value.is_none() && !c.secrets.contains_key(&call) {
                return false;
            }
            let e = c.secrets.entry(call.clone()).or_default();
            let slot = e.slot(kind);
            if let Some(old) = slot.as_mut() {
                old.zeroize();
            }
            *slot = value.map(str::to_string);
            if e.is_empty() {
                c.secrets.remove(&call);
            }
            true
        })
    }

    /// Anmelde-Passwort (Login oder SysOp) an der Gegenstelle `remote` für das
    /// eigene Rufzeichen `own` (eine SSID zählt nicht).
    pub fn get_login(
        &mut self,
        remote: &str,
        own: &str,
        kind: SecretKind,
    ) -> Result<Option<Zeroizing<String>>, String> {
        if !matches!(kind, SecretKind::Login | SecretKind::Sysop) {
            return Err(MSG_LOGIN_KIND.into());
        }
        let remote = normalize(remote)?;
        let own = own_key(own)?;
        let c = self.content()?;
        Ok(c.secrets
            .get(&remote)
            .and_then(|e| e.logins.get(&own))
            .and_then(|l| match kind {
                SecretKind::Login => l.login.clone(),
                _ => l.sysop.clone(),
            })
            .map(Zeroizing::new))
    }

    /// Wie [`Vault::get_login`], wartet aber nie auf eine Entsperr-Abfrage
    /// (siehe [`Vault::get_without_unlock`]).
    pub fn get_login_without_unlock(
        &mut self,
        remote: &str,
        own: &str,
        kind: SecretKind,
    ) -> Result<Option<Zeroizing<String>>, String> {
        if self.key.is_none() && matches!(self.state, State::Unloaded) && self.vault_path().exists()
        {
            if let Ok(blob) = fs::read(self.key_path()) {
                if self.protector.may_prompt(&blob) {
                    return Err(MSG_TRANSIENT.to_string());
                }
            }
        }
        self.get_login(remote, own, kind)
    }

    /// Setzt ein Anmelde-Passwort (nur Login/SysOp); `None` oder leer entfernt es.
    pub fn set_login(
        &mut self,
        remote: &str,
        own: &str,
        kind: SecretKind,
        value: Option<&str>,
    ) -> Result<(), String> {
        if !matches!(kind, SecretKind::Login | SecretKind::Sysop) {
            return Err(MSG_LOGIN_KIND.into());
        }
        let remote = normalize(remote)?;
        let own = own_key(own)?;
        let value = value.filter(|v| !v.is_empty());
        self.update(|c| {
            let present = c
                .secrets
                .get(&remote)
                .is_some_and(|e| e.logins.contains_key(&own));
            if value.is_none() && !present {
                return false;
            }
            let e = c.secrets.entry(remote.clone()).or_default();
            let l = e.logins.entry(own.clone()).or_default();
            let slot = l.slot(kind).expect("Login oder SysOp");
            if let Some(old) = slot.as_mut() {
                old.zeroize();
            }
            *slot = value.map(str::to_string);
            if l.is_empty() {
                e.logins.remove(&own);
            }
            if e.is_empty() {
                c.secrets.remove(&remote);
            }
            true
        })
    }

    /// Alle Anmelde-Passwörter für das eigene Rufzeichen `own`, je
    /// Gegenstelle (Schlüssel wie im Tresor, mit SSID).
    pub fn logins_of(&mut self, own: &str) -> Result<BTreeMap<String, OwnLogin>, String> {
        let own = own_key(own)?;
        let c = self.content()?;
        Ok(c.secrets
            .iter()
            .filter_map(|(remote, e)| e.logins.get(&own).map(|l| (remote.clone(), l.clone())))
            .collect())
    }

    /// Gibt zurück, ob (Login, SysOp) an `remote` für `own` gespeichert sind.
    pub fn login_status(&mut self, remote: &str, own: &str) -> Result<(bool, bool), String> {
        let remote = normalize(remote)?;
        let own = own_key(own)?;
        let c = self.content()?;
        Ok(c.secrets
            .get(&remote)
            .and_then(|e| e.logins.get(&own))
            .map(|l| (l.login.is_some(), l.sysop.is_some()))
            .unwrap_or((false, false)))
    }

    /// Übernahme: die alten Passwörter `login`/`sysop` aller Einträge gehören
    /// dem eigenen Rufzeichen `own` und wandern nach `logins[own]` (ein dort
    /// vorhandener Wert wird ersetzt). Wiederholbar; liefert die Zahl der
    /// geänderten Einträge.
    pub fn migrate_logins_to(&mut self, own: &str) -> Result<usize, String> {
        let own = own_key(own)?;
        let mut moved = 0;
        self.update(|c| {
            for e in c.secrets.values_mut() {
                if e.login.is_none() && e.sysop.is_none() {
                    continue;
                }
                let (login, sysop) = (e.login.take(), e.sysop.take());
                let l = e.logins.entry(own.clone()).or_default();
                for (slot, value) in [(&mut l.login, login), (&mut l.sysop, sysop)] {
                    if value.is_some() {
                        if let Some(o) = slot.as_mut() {
                            o.zeroize();
                        }
                        *slot = value;
                    }
                }
                moved += 1;
            }
            moved > 0
        })?;
        Ok(moved)
    }

    /// Gibt zurück, ob (Login, SysOp, Mail) gespeichert sind.
    pub fn status(&mut self, call: &str) -> Result<(bool, bool, bool), String> {
        let call = normalize(call)?;
        let c = self.content()?;
        Ok(c.secrets
            .get(&call)
            .map(|e| (e.login.is_some(), e.sysop.is_some(), e.mail.is_some()))
            .unwrap_or((false, false, false)))
    }

    /// Nimmt die Stations-Passwörter (Login, SysOp) eines umbenannten
    /// Eintrags mit. Das Mail-Passwort gehört dem Mail-Benutzer, der
    /// Stationsschlüssel dem eigenen Rufzeichen, nicht dem Stationseintrag:
    /// beide bleiben unter ihrem Rufzeichen und werden unter dem neuen
    /// Rufzeichen nicht überschrieben.
    pub fn rename(&mut self, old: &str, new: &str) -> Result<(), String> {
        let old = normalize(old)?;
        let new = normalize(new)?;
        // Gleiches Rufzeichen: der Tresor wird gar nicht erst gelesen.
        if old == new {
            return Ok(());
        }
        self.update(|c| {
            let Some(e) = c.secrets.get_mut(&old) else {
                return false;
            };
            let login = e.login.take();
            let sysop = e.sysop.take();
            let logins = std::mem::take(&mut e.logins);
            if !e.has_own() {
                c.secrets.remove(&old);
            }
            // Vorhandene Stations-Passwörter unter dem neuen Rufzeichen (Rest
            // eines früher gescheiterten Löschens) werden ersetzt: das
            // Stationsverzeichnis lässt keine zwei Einträge mit demselben
            // Rufzeichen zu.
            let target = c.secrets.entry(new.clone()).or_default();
            for (slot, value) in [(&mut target.login, login), (&mut target.sysop, sysop)] {
                if let Some(o) = slot.as_mut() {
                    o.zeroize();
                }
                *slot = value;
            }
            target.logins = logins;
            if target.is_empty() {
                c.secrets.remove(&new);
            }
            true
        })
    }

    /// Entfernt die Stations-Passwörter (Login, SysOp) eines Rufzeichens;
    /// Mail-Passwort und Stationsschlüssel unter demselben Rufzeichen bleiben.
    pub fn remove(&mut self, call: &str) -> Result<(), String> {
        let call = normalize(call)?;
        self.update(|c| {
            let Some(e) = c.secrets.get_mut(&call) else {
                return false;
            };
            if !e.has_station_logins() {
                return false;
            }
            for slot in [&mut e.login, &mut e.sysop] {
                if let Some(o) = slot.as_mut() {
                    o.zeroize();
                }
                *slot = None;
            }
            e.logins.clear();
            if !e.has_own() {
                c.secrets.remove(&call);
            }
            true
        })
    }

    /// Löscht beide Dateien; danach ist der Tresor leer und nutzbar.
    pub fn reset(&mut self) -> Result<(), String> {
        // Alten Schlüssel-Blob merken, damit ein Schlüsselbund-Eintrag
        // mitgelöscht werden kann (nicht lesbar oder fehlend: nichts zu tun).
        let old_blob = fs::read(self.key_path()).ok();
        for p in [self.vault_path(), self.key_path()] {
            match fs::remove_file(&p) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("Passwortspeicher nicht löschbar: {e}")),
            }
        }
        if let Some(blob) = old_blob {
            self.protector.forget(&blob);
        }
        self.key = None;
        self.state = State::Loaded(Content::empty());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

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

    struct FailProtector;
    impl KeyProtector for FailProtector {
        fn protect(&self, key: &[u8]) -> Result<Vec<u8>, String> {
            XorProtector.protect(key)
        }
        fn unprotect(&self, _: &[u8]) -> Result<Zeroizing<Vec<u8>>, UnprotectError> {
            Err(UnprotectError::Invalid)
        }
    }

    /// Schlüsselschutz nicht verfügbar (wie unter Linux/Pi).
    struct NoProtectProtector;
    impl KeyProtector for NoProtectProtector {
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

    type Forgotten = Arc<Mutex<Vec<Vec<u8>>>>;

    /// Zählt Aufrufe, merkt vergessene Blobs; `transient` lässt die ersten
    /// `unprotect`-Aufrufe vorübergehend scheitern.
    struct SpyProtector {
        unprotects: Arc<AtomicUsize>,
        transient: usize,
        forgotten: Forgotten,
    }
    impl SpyProtector {
        fn new(transient: usize) -> (SpyProtector, Arc<AtomicUsize>, Forgotten) {
            let unprotects = Arc::new(AtomicUsize::new(0));
            let forgotten = Arc::new(Mutex::new(Vec::new()));
            (
                SpyProtector {
                    unprotects: unprotects.clone(),
                    transient,
                    forgotten: forgotten.clone(),
                },
                unprotects,
                forgotten,
            )
        }
    }
    impl KeyProtector for SpyProtector {
        fn protect(&self, key: &[u8]) -> Result<Vec<u8>, String> {
            XorProtector.protect(key)
        }
        fn unprotect(&self, blob: &[u8]) -> Result<Zeroizing<Vec<u8>>, UnprotectError> {
            let n = self.unprotects.fetch_add(1, Ordering::SeqCst);
            if n < self.transient {
                return Err(UnprotectError::Transient("gesperrt".into()));
            }
            XorProtector.unprotect(blob)
        }
        fn forget(&self, blob: &[u8]) {
            self.forgotten.lock().unwrap().push(blob.to_vec());
        }
    }

    fn vault(dir: &Path) -> Vault {
        Vault::new(dir.to_path_buf(), Box::new(XorProtector))
    }

    /// Lässt das Schreiben scheitern: ein Ordner belegt den Namen der Zwischendatei.
    fn block_writes(dir: &Path) -> PathBuf {
        let tmp = dir.join(format!("{VAULT_FILE}.tmp"));
        fs::create_dir(&tmp).unwrap();
        tmp
    }

    const PW: &str = "geheim-Passwort-4711";

    #[test]
    fn failed_first_save_leaves_vault_empty() {
        let d = tempfile::tempdir().unwrap();
        let mut v = Vault::new(d.path().to_path_buf(), Box::new(NoProtectProtector));
        assert!(v.set("OE2XZR-8", SecretKind::Login, Some(PW)).is_err());
        assert_eq!(v.status("OE2XZR-8").unwrap(), (false, false, false));
        assert!(v.get("OE2XZR-8", SecretKind::Login).unwrap().is_none());
    }

    #[test]
    fn failed_set_keeps_old_value_in_memory() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        v.set("OE2XZR-8", SecretKind::Login, Some(PW)).unwrap();
        block_writes(d.path());
        assert!(v.set("OE2XZR-8", SecretKind::Login, Some("neu")).is_err());
        assert!(v.set("OE2XZR-8", SecretKind::Sysop, Some("neu")).is_err());
        assert_eq!(
            v.get("OE2XZR-8", SecretKind::Login)
                .unwrap()
                .unwrap()
                .as_str(),
            PW
        );
        assert_eq!(v.status("OE2XZR-8").unwrap(), (true, false, false));
        assert!(v.remove("OE2XZR-8").is_err());
        assert_eq!(v.status("OE2XZR-8").unwrap(), (true, false, false));
    }

    #[test]
    fn failed_rename_keeps_secrets_under_old_call() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        v.set("OE2XZR-8", SecretKind::Login, Some("a")).unwrap();
        v.set("OE2XZR-8", SecretKind::Sysop, Some("b")).unwrap();
        block_writes(d.path());
        assert!(v.rename("OE2XZR-8", "OE2ABC").is_err());
        assert_eq!(v.status("OE2XZR-8").unwrap(), (true, true, false));
        assert_eq!(v.status("OE2ABC").unwrap(), (false, false, false));
    }

    #[test]
    fn io_error_is_retryable_without_reset_hint() {
        let d = tempfile::tempdir().unwrap();
        vault(d.path())
            .set("OE2XZR-8", SecretKind::Login, Some(PW))
            .unwrap();
        let path = d.path().join(VAULT_FILE);
        let key_path = d.path().join(KEY_FILE);
        let bytes = fs::read(&path).unwrap();
        let key = fs::read(&key_path).unwrap();
        // Vorübergehend nicht lesbar (hier: Ordner statt Datei).
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        let mut v = vault(d.path());
        let err = v.get("OE2XZR-8", SecretKind::Login).unwrap_err();
        assert!(!err.contains("zurückgesetzt"), "{err}");
        assert!(err.contains("vorübergehend"), "{err}");
        assert!(v.status("OE2XZR-8").is_err());
        // Kein Schreiben auf Verdacht: Schlüssel bleibt unberührt.
        assert!(v.set("OE2XZR-8", SecretKind::Login, Some("x")).is_err());
        assert_eq!(fs::read(&key_path).unwrap(), key);
        // Wieder lesbar: derselbe Tresor liest beim nächsten Zugriff neu.
        fs::remove_dir(&path).unwrap();
        fs::write(&path, &bytes).unwrap();
        assert_eq!(
            v.get("OE2XZR-8", SecretKind::Login)
                .unwrap()
                .unwrap()
                .as_str(),
            PW
        );
    }

    #[test]
    fn key_io_error_is_retryable() {
        let d = tempfile::tempdir().unwrap();
        vault(d.path())
            .set("OE2XZR-8", SecretKind::Login, Some(PW))
            .unwrap();
        let key_path = d.path().join(KEY_FILE);
        let key = fs::read(&key_path).unwrap();
        fs::remove_file(&key_path).unwrap();
        fs::create_dir(&key_path).unwrap();
        let mut v = vault(d.path());
        let err = v.status("OE2XZR-8").unwrap_err();
        assert!(!err.contains("zurückgesetzt"), "{err}");
        fs::remove_dir(&key_path).unwrap();
        fs::write(&key_path, &key).unwrap();
        assert_eq!(v.status("OE2XZR-8").unwrap(), (true, false, false));
    }

    #[test]
    fn missing_key_file_is_unreadable_with_reset_hint() {
        let d = tempfile::tempdir().unwrap();
        vault(d.path())
            .set("OE2XZR-8", SecretKind::Login, Some(PW))
            .unwrap();
        fs::remove_file(d.path().join(KEY_FILE)).unwrap();
        let mut v = vault(d.path());
        let err = v.status("OE2XZR-8").unwrap_err();
        assert!(err.contains("zurückgesetzt"), "{err}");
    }

    #[test]
    fn set_get_roundtrip_survives_reopen() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        v.set("OE2XZR-8", SecretKind::Login, Some(PW)).unwrap();
        let mut v2 = vault(d.path());
        let got = v2.get("OE2XZR-8", SecretKind::Login).unwrap().unwrap();
        assert_eq!(got.as_str(), PW);
        assert!(v2.get("OE2XZR-8", SecretKind::Sysop).unwrap().is_none());
    }

    #[test]
    fn missing_files_mean_empty_vault() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        assert!(v.get("OE2XZR-8", SecretKind::Login).unwrap().is_none());
        v.remove("OE2XZR-8").unwrap();
        v.set("OE2XZR-8", SecretKind::Login, None).unwrap();
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 0);
    }

    #[test]
    fn files_contain_no_plaintext() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        v.set("OE2XZR-8", SecretKind::Login, Some(PW)).unwrap();
        let dat = fs::read(d.path().join(VAULT_FILE)).unwrap();
        let key = fs::read(d.path().join(KEY_FILE)).unwrap();
        assert!(dat.starts_with(b"HTVAULT1"));
        for f in [&dat, &key] {
            assert!(!f.windows(PW.len()).any(|w| w == PW.as_bytes()));
        }
    }

    #[test]
    fn unreadable_vault_is_error_and_not_overwritten() {
        let d = tempfile::tempdir().unwrap();
        vault(d.path())
            .set("OE2XZR-8", SecretKind::Login, Some(PW))
            .unwrap();
        let path = d.path().join(VAULT_FILE);
        let mut bytes = fs::read(&path).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0xFF;
        fs::write(&path, &bytes).unwrap();
        let mut v = vault(d.path());
        assert!(v.get("OE2XZR-8", SecretKind::Login).is_err());
        assert!(v.set("OE2XZR-8", SecretKind::Login, Some("x")).is_err());
        assert!(v.status("OE2XZR-8").is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }

    #[test]
    fn wrong_key_file_is_error() {
        let d = tempfile::tempdir().unwrap();
        vault(d.path())
            .set("OE2XZR-8", SecretKind::Login, Some(PW))
            .unwrap();
        let mut v = Vault::new(d.path().to_path_buf(), Box::new(FailProtector));
        let err = v.get("OE2XZR-8", SecretKind::Login).unwrap_err();
        assert!(err.contains("nicht lesbar"), "{err}");
        assert!(!err.contains(PW));
    }

    #[test]
    fn remove_empty_value_deletes_entry() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        v.set("OE2XZR-8", SecretKind::Login, Some(PW)).unwrap();
        v.set("OE2XZR-8", SecretKind::Login, Some("")).unwrap();
        assert!(v.get("OE2XZR-8", SecretKind::Login).unwrap().is_none());
        assert_eq!(v.status("OE2XZR-8").unwrap(), (false, false, false));
        assert!(vault(d.path())
            .get("OE2XZR-8", SecretKind::Login)
            .unwrap()
            .is_none());
    }

    #[test]
    fn status_reports_both_kinds() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        assert_eq!(v.status("OE2XZR-8").unwrap(), (false, false, false));
        v.set("OE2XZR-8", SecretKind::Login, Some("a")).unwrap();
        assert_eq!(v.status("OE2XZR-8").unwrap(), (true, false, false));
        v.set("OE2XZR-8", SecretKind::Sysop, Some("b")).unwrap();
        assert_eq!(v.status("OE2XZR-8").unwrap(), (true, true, false));
        v.set("OE2XZR-8", SecretKind::Login, None).unwrap();
        assert_eq!(v.status("OE2XZR-8").unwrap(), (false, true, false));
    }

    #[test]
    fn rename_moves_and_remove_deletes() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        v.set("OE2XZR-8", SecretKind::Login, Some("a")).unwrap();
        v.set("OE2XZR-8", SecretKind::Sysop, Some("b")).unwrap();
        v.rename("OE2XZR-8", "OE2ABC").unwrap();
        assert_eq!(v.status("OE2XZR-8").unwrap(), (false, false, false));
        assert_eq!(v.status("OE2ABC").unwrap(), (true, true, false));
        v.remove("OE2ABC").unwrap();
        assert_eq!(
            vault(d.path()).status("OE2ABC").unwrap(),
            (false, false, false)
        );
    }

    #[test]
    fn station_rename_and_remove_keep_mail_secret() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        v.set("OE2WAO", SecretKind::Mail, Some("tcp-pw")).unwrap();
        // Stationseintrag mit demselben Rufzeichen: Login dazu, umbenennen.
        v.set("OE2WAO", SecretKind::Login, Some("login")).unwrap();
        v.rename("OE2WAO", "OE2WAO-1").unwrap();
        assert_eq!(v.status("OE2WAO").unwrap(), (false, false, true));
        assert_eq!(v.status("OE2WAO-1").unwrap(), (true, false, false));
        // Löschen eines Stationseintrags mit dem Mail-Rufzeichen.
        v.set("OE2WAO", SecretKind::Sysop, Some("sysop")).unwrap();
        v.remove("OE2WAO").unwrap();
        assert_eq!(v.status("OE2WAO").unwrap(), (false, false, true));
        // Andere Station auf das Mail-Rufzeichen umbenennen: Mail bleibt,
        // Login kommt dazu.
        v.rename("OE2WAO-1", "OE2WAO").unwrap();
        assert_eq!(v.status("OE2WAO").unwrap(), (true, false, true));
        assert_eq!(v.status("OE2WAO-1").unwrap(), (false, false, false));
        assert_eq!(
            vault(d.path())
                .get("OE2WAO", SecretKind::Mail)
                .unwrap()
                .unwrap()
                .as_str(),
            "tcp-pw"
        );
        // Mail-Benutzer unter einem Rufzeichen umbenennen, das nur Mail hat:
        // nichts zieht mit, nichts wird überschrieben.
        v.set("OE2XYZ", SecretKind::Mail, Some("anders")).unwrap();
        v.rename("OE2XYZ", "OE2WAO").unwrap();
        assert_eq!(
            v.get("OE2WAO", SecretKind::Mail).unwrap().unwrap().as_str(),
            "tcp-pw"
        );
        assert!(v.status("OE2XYZ").unwrap().2);
    }

    #[test]
    fn reset_deletes_files() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        v.set("OE2XZR-8", SecretKind::Login, Some(PW)).unwrap();
        fs::write(d.path().join(VAULT_FILE), b"kaputt").unwrap();
        let mut v2 = vault(d.path());
        assert!(v2.status("OE2XZR-8").is_err());
        v2.reset().unwrap();
        assert!(!d.path().join(VAULT_FILE).exists());
        assert!(!d.path().join(KEY_FILE).exists());
        assert_eq!(v2.status("OE2XZR-8").unwrap(), (false, false, false));
        v2.set("OE2XZR-8", SecretKind::Login, Some("neu")).unwrap();
        assert!(vault(d.path())
            .get("OE2XZR-8", SecretKind::Login)
            .unwrap()
            .is_some());
    }

    #[test]
    fn call_is_normalized() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        v.set("oe2xzr-8", SecretKind::Login, Some(PW)).unwrap();
        assert!(v.get("OE2XZR-8", SecretKind::Login).unwrap().is_some());
        assert!(v
            .set("###", SecretKind::Login, Some("x"))
            .unwrap_err()
            .starts_with("Ungültiges Rufzeichen"));
    }

    #[test]
    fn debug_does_not_leak() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        v.set("OE2XZR-8", SecretKind::Login, Some(PW)).unwrap();
        assert!(!format!("{v:?}").contains(PW));
    }

    fn two_calls(v: &mut Vault) {
        v.set("OE2XZR-8", SecretKind::Login, Some("l1")).unwrap();
        v.set("OE2XZR-8", SecretKind::Sysop, Some("s1")).unwrap();
        v.set("OE2ABC", SecretKind::Login, Some("l2")).unwrap();
        v.set("OE2ABC", SecretKind::Sysop, Some("s2")).unwrap();
    }

    #[test]
    fn export_then_replace_roundtrip() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let mut v = vault(a.path());
        two_calls(&mut v);
        let json = v.export_all().unwrap();
        let val: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(val["version"], 1);
        assert_eq!(val["secrets"]["OE2XZR-8"]["login"], "l1");
        assert_eq!(val["secrets"]["OE2ABC"]["sysop"], "s2");
        let mut w = vault(b.path());
        w.replace_all(&json).unwrap();
        let mut w2 = vault(b.path());
        for (c, k, x) in [
            ("OE2XZR-8", SecretKind::Login, "l1"),
            ("OE2XZR-8", SecretKind::Sysop, "s1"),
            ("OE2ABC", SecretKind::Login, "l2"),
            ("OE2ABC", SecretKind::Sysop, "s2"),
        ] {
            assert_eq!(w2.get(c, k).unwrap().unwrap().as_str(), x);
        }
    }

    #[test]
    fn vault_winlink_secret_in_export() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        v.set("OE2WAO", SecretKind::Winlink, Some("wl-pw")).unwrap();
        v.set("OE2WAO", SecretKind::Mail, Some("tcp-pw")).unwrap();
        assert_eq!(
            v.get("OE2WAO", SecretKind::Winlink)
                .unwrap()
                .unwrap()
                .as_str(),
            "wl-pw"
        );
        // Getrennt vom Mail-Passwort.
        assert_eq!(
            v.get("OE2WAO", SecretKind::Mail).unwrap().unwrap().as_str(),
            "tcp-pw"
        );
        // Sicherung (Export/Einspielen) nimmt es mit.
        let json = v.export_all().unwrap();
        let other = tempfile::tempdir().unwrap();
        let mut w = vault(other.path());
        w.replace_all(&json).unwrap();
        assert_eq!(
            w.get("OE2WAO", SecretKind::Winlink)
                .unwrap()
                .unwrap()
                .as_str(),
            "wl-pw"
        );
        // Stationseintrag löschen/umbenennen lässt es stehen.
        w.set("OE2WAO", SecretKind::Login, Some("l")).unwrap();
        w.remove("OE2WAO").unwrap();
        w.rename("OE2WAO", "OE2XYZ").unwrap();
        w.set("OE2WAO", SecretKind::Mail, None).unwrap();
        assert_eq!(
            w.get("OE2WAO", SecretKind::Winlink)
                .unwrap()
                .unwrap()
                .as_str(),
            "wl-pw"
        );
        // Wert in der Oberfläche heißt `winlink`.
        assert_eq!(
            serde_json::to_string(&SecretKind::Winlink).unwrap(),
            "\"winlink\""
        );
        w.set("OE2WAO", SecretKind::Winlink, None).unwrap();
        assert!(w.get("OE2WAO", SecretKind::Winlink).unwrap().is_none());
    }

    #[test]
    fn vault_aprs_passcode_in_export() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        v.set("OE2WAO", SecretKind::Aprs, Some("12345")).unwrap();
        let json = v.export_all().unwrap();
        let other = tempfile::tempdir().unwrap();
        let mut w = vault(other.path());
        w.replace_all(&json).unwrap();
        assert_eq!(
            w.get("OE2WAO", SecretKind::Aprs).unwrap().unwrap().as_str(),
            "12345"
        );
        assert_eq!(
            serde_json::to_string(&SecretKind::Aprs).unwrap(),
            "\"aprs\""
        );
    }

    #[test]
    fn vault_json_without_aprs_key_loads() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        v.set("OE2WAO", SecretKind::Winlink, Some("wl")).unwrap();
        let json = v.export_all().unwrap();
        assert!(!json.contains("aprs"));
        let other = tempfile::tempdir().unwrap();
        let mut w = vault(other.path());
        w.replace_all(&json).unwrap();
        assert!(w.get("OE2WAO", SecretKind::Aprs).unwrap().is_none());
    }

    #[test]
    fn mail_secret_set_get_status_and_old_file() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        v.set("OE2WAO", SecretKind::Mail, Some("tcp-pw")).unwrap();
        assert!(!v.status("OE2XZR").unwrap().2);
        assert!(v.status("OE2WAO").unwrap().2);
        assert_eq!(v.status("OE2WAO").unwrap(), (false, false, true));
        let mut v2 = vault(d.path());
        assert_eq!(
            v2.get("OE2WAO", SecretKind::Mail)
                .unwrap()
                .unwrap()
                .as_str(),
            "tcp-pw"
        );
        // Export/Einspielen (Backup-Weg) nimmt das Mail-Passwort mit.
        let json = v2.export_all().unwrap();
        let other = tempfile::tempdir().unwrap();
        let mut w = vault(other.path());
        w.replace_all(&json).unwrap();
        assert_eq!(
            w.get("OE2WAO", SecretKind::Mail).unwrap().unwrap().as_str(),
            "tcp-pw"
        );
        // Direktes Entfernen über `set` löscht es.
        w.set("OE2WAO", SecretKind::Mail, None).unwrap();
        assert!(!w.status("OE2WAO").unwrap().2);
        // Alte Datei ohne Feld `mail` bleibt lesbar.
        w.replace_all(r#"{"version":1,"secrets":{"OE2NEU":{"login":"x"}}}"#)
            .unwrap();
        assert!(!w.status("OE2NEU").unwrap().2);
        assert_eq!(w.status("OE2NEU").unwrap(), (true, false, false));
    }

    #[test]
    fn replace_all_rejects_bad_json_and_keeps_old() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        two_calls(&mut v);
        for bad in [
            "kein json",
            r#"{"version":2,"secrets":{}}"#,
            r#"{"version":1,"secrets":{"":{"login":"geheimX"}}}"#,
            r#"{"version":1,"secrets":{"!!!":{"login":"geheimX"}}}"#,
        ] {
            let err = v.replace_all(bad).unwrap_err();
            assert!(!err.contains("geheimX"), "{err}");
        }
        assert_eq!(v.status("OE2XZR-8").unwrap(), (true, true, false));
        assert_eq!(
            vault(d.path()).status("OE2ABC").unwrap(),
            (true, true, false)
        );
    }

    #[test]
    fn replace_all_with_empty_clears() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        two_calls(&mut v);
        v.replace_all(r#"{"version":1,"secrets":{"OE2NEU":{"login":"","sysop":""}}}"#)
            .unwrap();
        assert_eq!(v.status("OE2XZR-8").unwrap(), (false, false, false));
        assert_eq!(v.status("OE2NEU").unwrap(), (false, false, false));
        assert_eq!(
            vault(d.path()).status("OE2ABC").unwrap(),
            (false, false, false)
        );
    }

    #[test]
    fn seal_open_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        let sealed = v.seal_local(PW.as_bytes()).unwrap();
        assert!(sealed.starts_with(b"HTVAULT1"));
        assert!(!sealed.windows(PW.len()).any(|w| w == PW.as_bytes()));
        // Auch ein neues Vault-Objekt im selben Ordner öffnet es.
        let mut v2 = vault(d.path());
        assert_eq!(v2.open_local(&sealed).unwrap().as_slice(), PW.as_bytes());
        let mut bad = sealed.clone();
        let last = bad.len() - 1;
        bad[last] ^= 1;
        assert!(v2.open_local(&bad).is_err());
        assert!(v2.open_local(b"kurz").is_err());
    }

    #[test]
    fn open_local_with_other_key_fails() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let sealed = vault(a.path()).seal_local(PW.as_bytes()).unwrap();
        let mut other = vault(b.path());
        other.seal_local(b"x").unwrap();
        let err = other.open_local(&sealed).unwrap_err();
        assert!(!err.contains(PW));
        // Ohne Schlüsseldatei: Fehler, kein neuer Schlüssel.
        let c = tempfile::tempdir().unwrap();
        assert!(vault(c.path()).open_local(&sealed).is_err());
        assert!(!c.path().join(KEY_FILE).exists());
    }

    #[test]
    fn failed_save_in_replace_all_keeps_memory() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        two_calls(&mut v);
        block_writes(d.path());
        assert!(v
            .replace_all(r#"{"version":1,"secrets":{"OE2NEU":{"login":"n"}}}"#)
            .is_err());
        assert_eq!(v.status("OE2XZR-8").unwrap(), (true, true, false));
        assert_eq!(v.status("OE2NEU").unwrap(), (false, false, false));
    }

    #[test]
    fn available_follows_protector() {
        let d = tempfile::tempdir().unwrap();
        assert!(vault(d.path()).available());
        assert!(!Vault::new(d.path().to_path_buf(), Box::new(NoProtectProtector)).available());
        // macOS und andere: kein Schlüsselschutz; Windows und Linux: vorhanden.
        let expected = cfg!(any(windows, all(unix, not(target_os = "macos"))));
        assert_eq!(
            Vault::new(d.path().to_path_buf(), system_protector()).available(),
            expected
        );
    }

    #[test]
    fn permanent_message_has_no_windows_text() {
        let d = tempfile::tempdir().unwrap();
        vault(d.path())
            .set("OE2XZR-8", SecretKind::Login, Some(PW))
            .unwrap();
        fs::remove_file(d.path().join(KEY_FILE)).unwrap();
        let err = vault(d.path()).status("OE2XZR-8").unwrap_err();
        assert_eq!(
            err,
            "Passwortspeicher nicht lesbar (anderer Benutzer, anderer Rechner oder beschädigt). Er kann im Stationsformular zurückgesetzt werden."
        );
    }

    #[test]
    fn transient_error_does_not_mark_unreadable() {
        let d = tempfile::tempdir().unwrap();
        vault(d.path())
            .set("OE2XZR-8", SecretKind::Login, Some(PW))
            .unwrap();
        let (spy, _, _) = SpyProtector::new(1);
        let mut v = Vault::new(d.path().to_path_buf(), Box::new(spy));
        let err = v.status("OE2XZR-8").unwrap_err();
        assert_eq!(
            err,
            "Schlüsselbund gesperrt oder nicht erreichbar. Bitte entsperren und erneut versuchen."
        );
        assert!(!err.contains("zurückgesetzt"));
        // Entsperrt: derselbe Tresor liest beim nächsten Zugriff neu.
        assert_eq!(v.status("OE2XZR-8").unwrap(), (true, false, false));
        assert_eq!(
            v.get("OE2XZR-8", SecretKind::Login)
                .unwrap()
                .unwrap()
                .as_str(),
            PW
        );
    }

    #[test]
    fn transient_error_in_ensure_key_reports_transient_text() {
        let d = tempfile::tempdir().unwrap();
        let sealed = vault(d.path()).seal_local(PW.as_bytes()).unwrap();
        let (spy, _, _) = SpyProtector::new(2);
        let mut v = Vault::new(d.path().to_path_buf(), Box::new(spy));
        for _ in 0..2 {
            let err = v.seal_local(b"x").unwrap_err();
            assert!(err.starts_with("Schlüsselbund gesperrt"), "{err}");
        }
        let opened = v.open_local(&sealed);
        assert_eq!(opened.unwrap().as_slice(), PW.as_bytes());
    }

    #[test]
    fn save_with_locked_keyring_keeps_existing_key_file() {
        let d = tempfile::tempdir().unwrap();
        // vault.key vorhanden (z. B. durch seal_local), aber noch kein vault.dat.
        let sealed = vault(d.path()).seal_local(PW.as_bytes()).unwrap();
        let key_path = d.path().join(KEY_FILE);
        let key_before = fs::read(&key_path).unwrap();
        let (spy, _, _) = SpyProtector::new(1);
        let mut v = Vault::new(d.path().to_path_buf(), Box::new(spy));
        let err = v.set("OE2XZR-8", SecretKind::Login, Some("x")).unwrap_err();
        assert!(err.starts_with("Schlüsselbund gesperrt"), "{err}");
        assert_eq!(fs::read(&key_path).unwrap(), key_before);
        assert!(!d.path().join(VAULT_FILE).exists());
        // Entsperrt: Speichern gelingt mit demselben Schlüssel.
        v.set("OE2XZR-8", SecretKind::Login, Some("x")).unwrap();
        assert_eq!(fs::read(&key_path).unwrap(), key_before);
        let opened = vault(d.path()).open_local(&sealed).unwrap();
        assert_eq!(opened.as_slice(), PW.as_bytes());
    }

    #[test]
    fn failed_key_write_forgets_new_keyring_entry() {
        let d = tempfile::tempdir().unwrap();
        // Ein Ordner belegt den Namen der Zwischendatei von vault.key.
        fs::create_dir(d.path().join(format!("{KEY_FILE}.tmp"))).unwrap();
        let (spy, _, forgotten) = SpyProtector::new(0);
        let mut v = Vault::new(d.path().to_path_buf(), Box::new(spy));
        assert!(v.seal_local(b"x").is_err());
        assert_eq!(forgotten.lock().unwrap().len(), 1);
    }

    #[test]
    fn reset_calls_forget_with_old_blob() {
        let d = tempfile::tempdir().unwrap();
        vault(d.path())
            .set("OE2XZR-8", SecretKind::Login, Some(PW))
            .unwrap();
        let blob = fs::read(d.path().join(KEY_FILE)).unwrap();
        let (spy, _, forgotten) = SpyProtector::new(0);
        let mut v = Vault::new(d.path().to_path_buf(), Box::new(spy));
        v.reset().unwrap();
        assert_eq!(*forgotten.lock().unwrap(), vec![blob]);
        // Ohne Schlüsseldatei: nichts zu vergessen, Zurücksetzen geht trotzdem.
        v.reset().unwrap();
        assert_eq!(forgotten.lock().unwrap().len(), 1);
    }

    /// Wie `SpyProtector`, aber `unprotect` könnte auf eine Abfrage warten.
    struct PromptProtector(SpyProtector);
    impl KeyProtector for PromptProtector {
        fn protect(&self, key: &[u8]) -> Result<Vec<u8>, String> {
            self.0.protect(key)
        }
        fn unprotect(&self, blob: &[u8]) -> Result<Zeroizing<Vec<u8>>, UnprotectError> {
            self.0.unprotect(blob)
        }
        fn may_prompt(&self, _: &[u8]) -> bool {
            true
        }
    }

    #[test]
    fn get_without_unlock_never_unprotects_before_preload() {
        let d = tempfile::tempdir().unwrap();
        vault(d.path())
            .set("OE2XZR-8", SecretKind::Login, Some(PW))
            .unwrap();
        let (spy, unprotects, _) = SpyProtector::new(0);
        let mut v = Vault::new(d.path().to_path_buf(), Box::new(PromptProtector(spy)));
        let err = v
            .get_without_unlock("OE2XZR-8", SecretKind::Login)
            .unwrap_err();
        assert_eq!(err, MSG_TRANSIENT);
        assert!(is_transient_error(&err));
        assert_eq!(unprotects.load(Ordering::SeqCst), 0);
        v.preload().unwrap();
        let got = v.get_without_unlock("OE2XZR-8", SecretKind::Login);
        assert_eq!(got.unwrap().unwrap().as_str(), PW);
        assert_eq!(unprotects.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn get_without_unlock_without_vault_file_is_none() {
        let d = tempfile::tempdir().unwrap();
        let (spy, unprotects, _) = SpyProtector::new(0);
        let mut v = Vault::new(d.path().to_path_buf(), Box::new(PromptProtector(spy)));
        assert!(v
            .get_without_unlock("OE2XZR-8", SecretKind::Login)
            .unwrap()
            .is_none());
        assert_eq!(unprotects.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn get_without_unlock_behaves_like_get_without_prompt() {
        let d = tempfile::tempdir().unwrap();
        vault(d.path())
            .set("OE2XZR-8", SecretKind::Login, Some(PW))
            .unwrap();
        let mut v = vault(d.path());
        let got = v.get_without_unlock("OE2XZR-8", SecretKind::Login);
        assert_eq!(got.unwrap().unwrap().as_str(), PW);
    }

    #[test]
    fn transient_error_classification() {
        assert!(is_transient_error(MSG_TRANSIENT));
        assert!(is_transient_error(&format!("{MSG_IO} (x)")));
        assert!(!is_transient_error(MSG_UNREADABLE));
    }

    #[test]
    fn preload_without_key_file_creates_nothing() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        v.preload().unwrap();
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 0);
    }

    #[test]
    fn preload_loads_existing_key() {
        let d = tempfile::tempdir().unwrap();
        vault(d.path())
            .set("OE2XZR-8", SecretKind::Login, Some(PW))
            .unwrap();
        let (spy, unprotects, _) = SpyProtector::new(0);
        let mut v = Vault::new(d.path().to_path_buf(), Box::new(spy));
        v.preload().unwrap();
        assert_eq!(unprotects.load(Ordering::SeqCst), 1);
        assert_eq!(
            v.get("OE2XZR-8", SecretKind::Login)
                .unwrap()
                .unwrap()
                .as_str(),
            PW
        );
        assert_eq!(unprotects.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn preload_transient_error_is_reported_and_retryable() {
        let d = tempfile::tempdir().unwrap();
        vault(d.path())
            .set("OE2XZR-8", SecretKind::Login, Some(PW))
            .unwrap();
        let (spy, _, _) = SpyProtector::new(1);
        let mut v = Vault::new(d.path().to_path_buf(), Box::new(spy));
        let err = v.preload().unwrap_err();
        assert!(err.starts_with("Schlüsselbund gesperrt"), "{err}");
        assert_eq!(v.status("OE2XZR-8").unwrap(), (true, false, false));
    }

    #[cfg(unix)]
    #[test]
    fn key_file_permissions_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        vault(d.path())
            .set("OE2XZR-8", SecretKind::Login, Some(PW))
            .unwrap();
        for f in [KEY_FILE, VAULT_FILE] {
            let mode = fs::metadata(d.path().join(f)).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "{f}");
        }
        // Zu weite Rechte werden beim Lesen auf 0600 gesetzt.
        let key = d.path().join(KEY_FILE);
        fs::set_permissions(&key, fs::Permissions::from_mode(0o644)).unwrap();
        vault(d.path()).status("OE2XZR-8").unwrap();
        let mode = fs::metadata(&key).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    fn login_of(v: &mut Vault, remote: &str, own: &str, kind: SecretKind) -> Option<String> {
        v.get_login(remote, own, kind)
            .unwrap()
            .map(|p| p.as_str().to_string())
    }

    #[test]
    fn vault_login_moves_and_keeps_password() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        v.set("OE2XZR-8", SecretKind::Login, Some("pw")).unwrap();
        v.set("OE2XZR-8", SecretKind::Sysop, Some("sys")).unwrap();
        v.set("OE2XZR-8", SecretKind::Mail, Some("mail")).unwrap();
        v.set("OE5BOX", SecretKind::Login, Some("box")).unwrap();
        assert_eq!(v.migrate_logins_to("oe2wao-3").unwrap(), 2);
        let mut v = vault(d.path());
        assert_eq!(
            login_of(&mut v, "OE2XZR-8", "OE2WAO", SecretKind::Login).as_deref(),
            Some("pw")
        );
        assert_eq!(
            login_of(&mut v, "oe2xzr-8", "OE2WAO-1", SecretKind::Sysop).as_deref(),
            Some("sys")
        );
        assert_eq!(
            login_of(&mut v, "OE5BOX", "OE2WAO", SecretKind::Login).as_deref(),
            Some("box")
        );
        // Alte Felder geleert, Mail-Passwort bleibt.
        assert_eq!(v.status("OE2XZR-8").unwrap(), (false, false, true));
        // Ein anderes Rufzeichen hat nichts.
        assert_eq!(
            login_of(&mut v, "OE2XZR-8", "OE2XKL", SecretKind::Login),
            None
        );
        // Wiederholbar: nichts mehr zu tun.
        assert_eq!(v.migrate_logins_to("OE2WAO").unwrap(), 0);
        assert_eq!(
            login_of(&mut v, "OE2XZR-8", "OE2WAO", SecretKind::Login).as_deref(),
            Some("pw")
        );
    }

    #[test]
    fn logins_per_own_call_in_vault() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        v.set_login("OE2XZR-8", "OE2WAO", SecretKind::Login, Some("a"))
            .unwrap();
        v.set_login("OE2XZR-8", "OE2XKL", SecretKind::Login, Some("b"))
            .unwrap();
        v.set_login("OE2XZR-8", "OE2XKL", SecretKind::Sysop, Some("c"))
            .unwrap();
        assert!(v
            .set_login("OE2XZR-8", "OE2WAO", SecretKind::Mail, Some("x"))
            .is_err());
        assert!(v
            .get_login("OE2XZR-8", "OE2WAO", SecretKind::StationKey)
            .is_err());
        let mut v = vault(d.path());
        assert_eq!(
            login_of(&mut v, "OE2XZR-8", "OE2WAO", SecretKind::Login).as_deref(),
            Some("a")
        );
        assert_eq!(
            login_of(&mut v, "OE2XZR-8", "OE2XKL", SecretKind::Login).as_deref(),
            Some("b")
        );
        assert_eq!(
            login_of(&mut v, "OE2XZR-8", "OE2WAO", SecretKind::Sysop),
            None
        );
        // Leerer Wert entfernt; ohne Inhalt verschwindet der Eintrag.
        v.set_login("OE2XZR-8", "OE2XKL", SecretKind::Login, Some(""))
            .unwrap();
        v.set_login("OE2XZR-8", "OE2XKL", SecretKind::Sysop, None)
            .unwrap();
        assert_eq!(
            login_of(&mut v, "OE2XZR-8", "OE2XKL", SecretKind::Login),
            None
        );
        // Umbenennen nimmt die Anmeldungen mit, Löschen entfernt sie.
        v.rename("OE2XZR-8", "OE2XZR-9").unwrap();
        assert_eq!(
            login_of(&mut v, "OE2XZR-8", "OE2WAO", SecretKind::Login),
            None
        );
        assert_eq!(
            login_of(&mut v, "OE2XZR-9", "OE2WAO", SecretKind::Login).as_deref(),
            Some("a")
        );
        v.remove("OE2XZR-9").unwrap();
        assert_eq!(
            login_of(
                &mut vault(d.path()),
                "OE2XZR-9",
                "OE2WAO",
                SecretKind::Login
            ),
            None
        );
    }

    #[test]
    fn logins_survive_export_and_replace_all() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        v.set_login("OE2XZR-8", "OE2WAO", SecretKind::Login, Some("a"))
            .unwrap();
        let json = v.export_all().unwrap();
        let d2 = tempfile::tempdir().unwrap();
        let mut v2 = vault(d2.path());
        v2.replace_all(&json).unwrap();
        assert_eq!(
            login_of(&mut v2, "OE2XZR-8", "OE2WAO", SecretKind::Login).as_deref(),
            Some("a")
        );
        // Alte Sicherung ohne `logins`: Felder bleiben lesbar und lassen sich übernehmen.
        v2.replace_all(r#"{"version":1,"secrets":{"OE2XZR-8":{"login":"alt"}}}"#)
            .unwrap();
        assert_eq!(v2.migrate_logins_to("OE2WAO").unwrap(), 1);
        assert_eq!(
            login_of(&mut v2, "OE2XZR-8", "OE2WAO", SecretKind::Login).as_deref(),
            Some("alt")
        );
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_roundtrip() {
        let p = system_protector();
        let key = [7u8; 32];
        let blob = p.protect(&key).unwrap();
        assert_ne!(blob, key.to_vec());
        assert_eq!(p.unprotect(&blob).unwrap().as_slice(), &key);
        assert!(p.unprotect(b"muell").is_err());
    }
}
