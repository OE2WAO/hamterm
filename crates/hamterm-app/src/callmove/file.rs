//! Dateiformat `.hamterm-call`: wie `.htbak` (ZIP, mit Passwort geschützt),
//! Manifest mit `kind = "call"`, Inhalt `call.json`, `secrets.json`,
//! `data.sqlite`.

use std::collections::BTreeMap;
use std::fmt;

use hamterm_ax25::Callsign;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

use crate::backup::format::{self, Contents, FormatError, Kind, Manifest, FORMAT};
use crate::own_calls::CallSettings;
use crate::store::SCHEMA_VERSION;

/// Dateiendung der Rufzeichen-Datei.
pub const CALL_EXT: &str = "hamterm-call";

const KIND_CALL: &str = "call";
const CALL_JSON: &str = "call.json";
const SECRETS_JSON: &str = "secrets.json";
const DATA_FILE: &str = "data.sqlite";

/// Passwörter und Schlüssel eines Rufzeichens.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CallSecrets {
    #[serde(default)]
    pub station_key: Option<String>,
    #[serde(default)]
    pub station_key_old: Option<String>,
    #[serde(default)]
    pub mail_user: String,
    #[serde(default)]
    pub mail_password: Option<String>,
    /// Passwort des Winlink-Kontos (Schlüssel im Tresor: das Rufzeichen).
    #[serde(default)]
    pub winlink_password: Option<String>,
    /// Anmeldedaten je Stations-Rufzeichen.
    #[serde(default)]
    pub logins: BTreeMap<String, LoginSecret>,
}

/// Login- und SysOp-Passwort einer Station.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LoginSecret {
    #[serde(default)]
    pub login: Option<String>,
    #[serde(default)]
    pub sysop: Option<String>,
}

fn wipe(s: &mut Option<String>) {
    if let Some(s) = s {
        s.zeroize();
    }
}

impl Drop for LoginSecret {
    fn drop(&mut self) {
        wipe(&mut self.login);
        wipe(&mut self.sysop);
    }
}

impl Drop for CallSecrets {
    fn drop(&mut self) {
        wipe(&mut self.station_key);
        wipe(&mut self.station_key_old);
        wipe(&mut self.mail_password);
        wipe(&mut self.winlink_password);
        self.mail_user.zeroize();
    }
}

// Kein Klartext in Debug-Ausgaben.
impl fmt::Debug for LoginSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LoginSecret(..)")
    }
}

impl fmt::Debug for CallSecrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CallSecrets(..)")
    }
}

/// Inhalt einer Rufzeichen-Datei.
pub struct CallFile {
    pub call: String,
    pub app_version: String,
    /// ISO-8601 mit Zeitzone.
    pub created: String,
    pub schema_version: i64,
    pub settings: CallSettings,
    pub secrets: CallSecrets,
    /// SQLite-Datenbank mit den Daten dieses Rufzeichens.
    pub db: Zeroizing<Vec<u8>>,
}

impl fmt::Debug for CallFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CallFile")
            .field("call", &self.call)
            .field("schema_version", &self.schema_version)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, PartialEq)]
pub enum CallFileError {
    NotACallFile,
    IsBackup,
    NewerVersion,
    Format(FormatError),
    Invalid(String),
}

impl fmt::Display for CallFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CallFileError::NotACallFile => write!(f, "Keine hamterm-Rufzeichen-Datei"),
            CallFileError::IsBackup => {
                write!(f, "Das ist eine Sicherung, keine Rufzeichen-Datei")
            }
            CallFileError::NewerVersion => write!(
                f,
                "Datei stammt von einer neueren hamterm-Version, bitte hamterm aktualisieren"
            ),
            CallFileError::Format(e) => write!(f, "{e}"),
            CallFileError::Invalid(why) => write!(f, "Rufzeichen-Datei ungültig: {why}"),
        }
    }
}

impl std::error::Error for CallFileError {}

/// Grundrufzeichen ohne SSID, in Großschreibung.
fn check_call(call: &str) -> Result<(), String> {
    let parsed = Callsign::parse(call).map_err(|e| format!("Rufzeichen ungültig ({e})"))?;
    if call != call.to_ascii_uppercase() {
        return Err("Rufzeichen nicht in Großschreibung".into());
    }
    if call.contains('-') || parsed.ssid != 0 {
        return Err("Rufzeichen darf keine SSID enthalten".into());
    }
    Ok(())
}

/// Erzeugt den Dateiinhalt. Ports der Unterkonfigurationen werden geleert
/// (sie gelten nur auf dem Quellrechner).
pub fn write_call_file(f: &CallFile, password: &str) -> Result<Vec<u8>, String> {
    crate::keys::check_password(password)?;
    check_call(&f.call)?;
    if f.settings.call != f.call {
        return Err("Rufzeichen stimmt nicht mit den Einstellungen überein".into());
    }
    let mut settings = f.settings.clone();
    for p in &mut settings.profiles {
        p.ports.clear();
    }
    let call_json = serde_json::to_vec(&settings).map_err(|e| e.to_string())?;
    let secrets_json = serde_json::to_vec(&f.secrets).map_err(|e| e.to_string())?;
    let mut files = BTreeMap::new();
    files.insert(CALL_JSON.to_string(), Zeroizing::new(call_json));
    files.insert(SECRETS_JSON.to_string(), Zeroizing::new(secrets_json));
    files.insert(DATA_FILE.to_string(), f.db.clone());
    let zip = format::pack(&Contents {
        manifest: Manifest {
            format: FORMAT,
            app_version: f.app_version.clone(),
            created: f.created.clone(),
            schema_version: f.schema_version,
            parts: Vec::new(),
            kind: Some(KIND_CALL.into()),
        },
        files,
    })
    .map(Zeroizing::new)?;
    format::encrypt(&zip, password)
}

fn format_err(e: FormatError) -> CallFileError {
    match e {
        FormatError::NotABackup => CallFileError::NotACallFile,
        FormatError::UnsupportedFormat(v) if v > FORMAT => CallFileError::NewerVersion,
        e => CallFileError::Format(e),
    }
}

/// Liest und prüft eine Rufzeichen-Datei.
pub fn read_call_file(data: &[u8], password: &str) -> Result<CallFile, CallFileError> {
    match format::detect(data).map_err(format_err)? {
        // Ungeschützte Sicherung (ZIP mit Sicherungs-Manifest) gezielt melden.
        Kind::Plain => {
            return Err(match format::unpack(data) {
                Ok(c) if c.manifest.kind.is_none() => CallFileError::IsBackup,
                _ => CallFileError::NotACallFile,
            })
        }
        Kind::Encrypted => {}
    }
    let zip = format::decrypt(data, password).map_err(format_err)?;
    let mut c = format::unpack(&zip).map_err(format_err)?;
    match c.manifest.kind.as_deref() {
        Some(KIND_CALL) => {}
        None => return Err(CallFileError::IsBackup),
        Some(_) => return Err(CallFileError::NotACallFile),
    }
    if c.manifest.schema_version > SCHEMA_VERSION {
        return Err(CallFileError::NewerVersion);
    }
    let invalid = |why: &str| CallFileError::Invalid(why.to_string());
    let call_json = c
        .files
        .remove(CALL_JSON)
        .ok_or_else(|| invalid("call.json fehlt"))?;
    let secrets_json = c
        .files
        .remove(SECRETS_JSON)
        .ok_or_else(|| invalid("secrets.json fehlt"))?;
    let db = c
        .files
        .remove(DATA_FILE)
        .ok_or_else(|| invalid("data.sqlite fehlt"))?;
    let settings: CallSettings =
        serde_json::from_slice(&call_json).map_err(|_| invalid("call.json unlesbar"))?;
    let secrets: CallSecrets =
        serde_json::from_slice(&secrets_json).map_err(|_| invalid("secrets.json unlesbar"))?;
    check_call(&settings.call).map_err(CallFileError::Invalid)?;
    if settings.call != settings.call.to_ascii_uppercase() {
        return Err(invalid("Rufzeichen nicht in Großschreibung"));
    }
    Ok(CallFile {
        call: settings.call.clone(),
        app_version: c.manifest.app_version,
        created: c.manifest.created,
        schema_version: c.manifest.schema_version,
        settings,
        secrets,
        db,
    })
}
