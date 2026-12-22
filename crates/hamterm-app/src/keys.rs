//! Eigener Stationsschlüssel: Lebenszyklus im Tresor, Schlüsselwechsel,
//! Export/Import als `.hamterm-key` (Protokoll `docs/protokolle/hamterm.md`
//! Abschnitte 9.1, 9.9, 9.10).
//!
//! Im Tresor liegt je eigenem Rufzeichen ohne SSID:
//! - [`SecretKind::StationKey`]: der aktuelle Schlüssel als JSON
//!   `{"sk":<base64 32 Byte>,"created_ms":…,"kc":{"old_fp":…,"sig":…}}`;
//!   `kc` ist der Schlüsselwechsel-Nachweis (alter Schlüssel unterschreibt
//!   diesen), gesendet bis 30 Tage nach `created_ms`.
//! - [`SecretKind::StationKeyOld`]: alle früheren Schlüssel als JSON-Liste
//!   desselben Formats (ohne `kc`), zum Öffnen älterer Mail.
//!
//! Geheimes Material liegt nur in `zeroize`-Typen und erscheint nie in
//! Meldungen oder Protokollen.

use argon2::{Algorithm, Argon2, Params, Version};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

use crate::hmode::sec::{
    fingerprint, fingerprint_text, normalize_call, sign_keychange, KeyChange, StationKey, FP_LEN,
};
use crate::vault::{SecretKind, StationSecrets, Vault};

/// So lange nach einem Wechsel wird der Nachweis in jedem HELLO gesendet.
pub const KEYCHANGE_DAYS: i64 = 30;
const KEYCHANGE_MS: i64 = KEYCHANGE_DAYS * 86_400_000;
/// Mindestlänge des Export-Passworts (Zeichen).
pub const MIN_PASSWORD: usize = 8;
/// Größte zulässige `.hamterm-key`-Datei (Byte); echte Dateien haben ≈ 250.
pub const MAX_KEY_FILE: usize = 4096;
/// Dateiendung der Exportdatei.
pub const FILE_EXT: &str = "hamterm-key";

const FILE_VERSION: u8 = 1;
/// Version der Schlüsseldatei ohne Passwort (Schlüssel im Klartext).
const FILE_VERSION_PLAIN: u8 = 2;
const AAD_CTX: &[u8] = b"hamterm-key-v1";
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;
const CT_LEN: usize = 64 + 16;

/// Argon2id-Parameter (m in KiB, t, p), die hamterm schreibt; Leser lehnen
/// kleinere ab.
#[cfg(not(test))]
const KDF: (u32, u32, u32) = (65536, 3, 1);
/// Nur in Tests: kleine Parameter, damit die Tests schnell laufen.
#[cfg(test)]
const KDF: (u32, u32, u32) = (64, 1, 1);
/// Obergrenzen beim Lesen (Schutz vor Speicher-/Zeitfressern).
const KDF_MAX: (u32, u32, u32) = (262144, 10, 4);

const MSG_BAD_FILE: &str = "Keine gültige hamterm-Schlüsseldatei";
const MSG_WRONG_PW: &str = "Passwort falsch oder Datei beschädigt";
const MSG_STORED: &str = "Gespeicherter Stationsschlüssel nicht lesbar";
const MSG_NO_KEY: &str = "Noch kein Stationsschlüssel vorhanden";
const MSG_NEED_PW: &str = "Die Schlüsseldatei ist mit Passwort geschützt, bitte Passwort eingeben";

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

// ---------------------------------------------------------------------------
// Format im Tresor

#[derive(Clone, Serialize, Deserialize)]
struct StoredKeyChange {
    /// Fingerabdruck des alten Schlüssels (base64, 8 Byte).
    old_fp: String,
    /// Signatur des alten Schlüssels über den neuen (base64, 64 Byte).
    sig: String,
}

#[derive(Serialize, Deserialize)]
struct StoredKey {
    /// Geheimer Schlüssel (Seed), base64.
    sk: String,
    created_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kc: Option<StoredKeyChange>,
}

impl Drop for StoredKey {
    fn drop(&mut self) {
        self.sk.zeroize();
    }
}

impl StoredKey {
    fn new(key: &StationKey, created_ms: i64, kc: Option<&KeyChange>) -> StoredKey {
        StoredKey {
            sk: B64.encode(key.to_bytes().as_slice()),
            created_ms,
            kc: kc.map(|kc| StoredKeyChange {
                old_fp: B64.encode(kc.old_fp),
                sig: B64.encode(kc.sig_old),
            }),
        }
    }

    fn parse(s: &str) -> Result<StoredKey, String> {
        serde_json::from_str(s).map_err(|_| MSG_STORED.to_string())
    }

    fn to_json(&self) -> Result<Zeroizing<String>, String> {
        serde_json::to_string(self)
            .map(Zeroizing::new)
            .map_err(|_| MSG_STORED.to_string())
    }

    fn key(&self) -> Result<StationKey, String> {
        let raw = Zeroizing::new(B64.decode(&self.sk).map_err(|_| MSG_STORED.to_string())?);
        let mut seed = Zeroizing::new([0u8; 32]);
        if raw.len() != seed.len() {
            return Err(MSG_STORED.into());
        }
        seed.copy_from_slice(&raw);
        Ok(StationKey::from_bytes(&seed))
    }

    fn public(&self) -> Option<[u8; 32]> {
        self.key().ok().map(|k| k.public())
    }

    fn keychange(&self) -> Option<KeyChange> {
        let kc = self.kc.as_ref()?;
        let old_fp: [u8; FP_LEN] = B64.decode(&kc.old_fp).ok()?.try_into().ok()?;
        let sig_old: [u8; 64] = B64.decode(&kc.sig).ok()?.try_into().ok()?;
        Some(KeyChange { old_fp, sig_old })
    }

    /// Kopie ohne Schlüsselwechsel-Nachweis (für die Liste der alten).
    fn retired(&self) -> StoredKey {
        StoredKey {
            sk: self.sk.clone(),
            created_ms: self.created_ms,
            kc: None,
        }
    }
}

fn parse_list(s: &str) -> Result<Vec<StoredKey>, String> {
    serde_json::from_str(s).map_err(|_| MSG_STORED.to_string())
}

fn list_json(list: &[StoredKey]) -> Result<Zeroizing<String>, String> {
    serde_json::to_string(list)
        .map(Zeroizing::new)
        .map_err(|_| MSG_STORED.to_string())
}

/// Hängt `k` an, falls derselbe öffentliche Schlüssel noch fehlt.
fn push_unique(list: &mut Vec<StoredKey>, k: StoredKey) {
    let pk = k.public();
    if pk.is_none() || list.iter().all(|o| o.public() != pk) {
        list.push(k);
    }
}

fn load(vault: &mut Vault, base: &str) -> Result<Option<StoredKey>, String> {
    match vault.get(base, SecretKind::StationKey)? {
        Some(s) => StoredKey::parse(&s).map(Some),
        None => Ok(None),
    }
}

fn load_old(vault: &mut Vault, base: &str) -> Result<Vec<StoredKey>, String> {
    match vault.get(base, SecretKind::StationKeyOld)? {
        Some(s) => parse_list(&s),
        None => Ok(Vec::new()),
    }
}

fn store(vault: &mut Vault, base: &str, k: &StoredKey) -> Result<(), String> {
    let json = k.to_json()?;
    vault.set(base, SecretKind::StationKey, Some(&json))
}

fn store_old(vault: &mut Vault, base: &str, list: &[StoredKey]) -> Result<(), String> {
    let json = list_json(list)?;
    vault.set(base, SecretKind::StationKeyOld, Some(&json))
}

/// Rufzeichen ohne SSID, wie es Schlüssel und Signaturen verwenden.
fn base(call: &str) -> Result<String, String> {
    normalize_call(call)
}

// ---------------------------------------------------------------------------
// Lebenszyklus

/// Anzeige in den Einstellungen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct KeyInfo {
    pub fingerprint: String,
    pub created_ms: i64,
}

/// Der Stationsschlüssel des Rufzeichens (SSID egal); erzeugt ihn beim
/// ersten Mal. Fehler, wenn der Tresor nicht nutzbar ist (dann höchstens
/// Protokollversion 2).
pub fn ensure_station_key(vault: &mut Vault, call: &str) -> Result<StationKey, String> {
    ensure_at(vault, call, now_ms())
}

fn ensure_at(vault: &mut Vault, call: &str, now: i64) -> Result<StationKey, String> {
    let base = base(call)?;
    if let Some(k) = load(vault, &base)? {
        return k.key();
    }
    let key = StationKey::generate();
    store(vault, &base, &StoredKey::new(&key, now, None))?;
    tracing::info!(
        "Neuer Stationsschlüssel für {base}: {}",
        fingerprint_text(&key.public())
    );
    Ok(key)
}

/// Der vorhandene Stationsschlüssel (ohne zu erzeugen).
pub fn station_key(vault: &mut Vault, call: &str) -> Result<Option<StationKey>, String> {
    let base = base(call)?;
    load(vault, &base)?.map(|k| k.key()).transpose()
}

/// Fingerabdruck und Erzeugungszeit des vorhandenen Schlüssels.
pub fn key_info(vault: &mut Vault, call: &str) -> Result<Option<KeyInfo>, String> {
    let base = base(call)?;
    let Some(k) = load(vault, &base)? else {
        return Ok(None);
    };
    Ok(Some(KeyInfo {
        fingerprint: fingerprint_text(&k.key()?.public()),
        created_ms: k.created_ms,
    }))
}

/// Schlüsselwechsel-Nachweis für das eigene HELLO: nur bis
/// [`KEYCHANGE_DAYS`] nach dem Wechsel (9.9).
pub fn pending_keychange(
    vault: &mut Vault,
    call: &str,
    now_ms: i64,
) -> Result<Option<KeyChange>, String> {
    let base = base(call)?;
    let Some(k) = load(vault, &base)? else {
        return Ok(None);
    };
    let age = now_ms.saturating_sub(k.created_ms);
    if !(0..KEYCHANGE_MS).contains(&age) {
        return Ok(None);
    }
    Ok(k.keychange())
}

/// Stationsschlüssel und Schlüsselwechsel-Nachweis aus dem Tresorwert
/// ([`SecretKind::StationKey`]), wie ihn die Engine über `Credentials`
/// liest (ohne Entsperr-Abfrage). Der Nachweis nur bis [`KEYCHANGE_DAYS`]
/// nach dem Wechsel, wie bei [`pending_keychange`].
pub fn station_key_from_secret(
    secret: &str,
    now_ms: i64,
) -> Result<(StationKey, Option<KeyChange>), String> {
    let k = StoredKey::parse(secret)?;
    let age = now_ms.saturating_sub(k.created_ms);
    let kc = (0..KEYCHANGE_MS)
        .contains(&age)
        .then(|| k.keychange())
        .flatten();
    Ok((k.key()?, kc))
}

/// Prüft, ob die Tresorwerte von Stationsschlüssel und alter Liste lesbar
/// sind (Rufzeichen-Datei beim Import).
pub(crate) fn validate_stored(current: Option<&str>, old: Option<&str>) -> Result<(), String> {
    if let Some(s) = current {
        StoredKey::parse(s)?.key()?;
    }
    if let Some(s) = old {
        for k in parse_list(s)? {
            k.key()?;
        }
    }
    Ok(())
}

/// Nur für Tests: Tresorwert eines Schlüssels (Format wie im Tresor).
#[cfg(test)]
pub(crate) fn secret_for_test(
    key: &StationKey,
    created_ms: i64,
    kc: Option<&KeyChange>,
) -> Zeroizing<String> {
    StoredKey::new(key, created_ms, kc).to_json().expect("JSON")
}

/// Alle früheren Schlüssel des Rufzeichens (älteste zuerst).
pub fn old_keys(vault: &mut Vault, call: &str) -> Result<Vec<StationKey>, String> {
    let base = base(call)?;
    load_old(vault, &base)?.iter().map(StoredKey::key).collect()
}

/// Neuer Schlüssel; der alte unterschreibt ihn (KEYCHANGE) und kommt in die
/// Liste der alten. Gegenstellen, die den alten kennen, übernehmen den neuen
/// ohne Warnung.
pub fn rotate(vault: &mut Vault, call: &str) -> Result<(StationKey, KeyChange), String> {
    rotate_at(vault, call, now_ms())
}

fn rotate_at(vault: &mut Vault, call: &str, now: i64) -> Result<(StationKey, KeyChange), String> {
    let base = base(call)?;
    let current = load(vault, &base)?.ok_or_else(|| MSG_NO_KEY.to_string())?;
    let old = current.key()?;
    let mut list = load_old(vault, &base)?;
    let new = StationKey::generate();
    let kc = sign_keychange(&old, &base, &new.public())?;
    // Erst die Liste: scheitert danach das Speichern des neuen, bleibt der
    // alte aktuell (doppelt in der Liste schadet nicht).
    push_unique(&mut list, current.retired());
    store_old(vault, &base, &list)?;
    store(vault, &base, &StoredKey::new(&new, now, Some(&kc)))?;
    tracing::info!(
        "Stationsschlüssel für {base} gewechselt: {} → {}",
        fingerprint_text(&old.public()),
        fingerprint_text(&new.public())
    );
    Ok((new, kc))
}

/// Übernimmt einen importierten Schlüssel als aktuellen. Der bisherige
/// kommt in die Liste der alten (ohne Schlüsselwechsel-Nachweis: der
/// importierte ist die bekannte Identität der Station).
pub fn install(vault: &mut Vault, call: &str, key: &StationKey) -> Result<(), String> {
    install_at(vault, call, key, now_ms())
}

fn install_at(vault: &mut Vault, call: &str, key: &StationKey, now: i64) -> Result<(), String> {
    let base = base(call)?;
    let pk = key.public();
    let current = load(vault, &base)?;
    if current.as_ref().and_then(StoredKey::public) == Some(pk) {
        return Ok(());
    }
    let mut list = load_old(vault, &base)?;
    let before = list.len();
    list.retain(|k| k.public() != Some(pk));
    let mut changed = list.len() != before;
    if let Some(c) = current {
        push_unique(&mut list, c.retired());
        changed = true;
    }
    if changed {
        store_old(vault, &base, &list)?;
    }
    store(vault, &base, &StoredKey::new(key, now, None))?;
    tracing::info!(
        "Stationsschlüssel für {base} importiert: {}",
        fingerprint_text(&pk)
    );
    Ok(())
}

/// Schlüssel aus einer Sicherung (Teil Stationsschlüssel) übernehmen, mit
/// denselben Regeln wie [`carry_over`]: Ist er ein Vorgänger des aktuellen,
/// bleibt der aktuelle aktiv. Liefert, ob er übernommen wurde.
pub fn install_from_backup(
    vault: &mut Vault,
    call: &str,
    key: &StationKey,
) -> Result<bool, String> {
    let base = base(call)?;
    let pk = key.public();
    if load_old(vault, &base)?
        .iter()
        .any(|k| k.public() == Some(pk))
    {
        return Ok(false);
    }
    install(vault, call, key)?;
    Ok(true)
}

/// Beim Einspielen einer Sicherung (`Vault::replace_all`): eigene
/// Stationsschlüssel gehen nie verloren, und ein früherer Schlüssel wird
/// nie still wieder aktiv.
/// - Fehlt der Schlüssel in der Sicherung (oder ist er dort nicht lesbar),
///   bleibt der aktuelle.
/// - Ist der Schlüssel der Sicherung ein Vorgänger des aktuellen (steht in
///   der Liste der alten), bleibt der aktuelle aktiv: Gegenstellen führen
///   den alten nach dem Wechsel als „ersetzt“ (9.9).
/// - Sonst (z. B. Neuinstallation mit eben erzeugtem Schlüssel) wird der
///   Schlüssel der Sicherung aktiv, der aktuelle kommt in die Liste der alten.
///
/// Die Listen werden vereinigt.
pub(crate) fn carry_over(current: &StationSecrets, incoming: &mut StationSecrets) {
    if current.station_key.is_none() && current.station_key_old.is_none() {
        return;
    }
    let cur_key = current.station_key.as_deref().map(StoredKey::parse);
    let cur_old = current.station_key_old.as_deref().map(parse_list);
    // Nicht lesbare Werte der Sicherung zählen als nicht vorhanden.
    let in_key = incoming
        .station_key
        .as_deref()
        .and_then(|s| StoredKey::parse(s).ok());
    let in_old = incoming
        .station_key_old
        .as_deref()
        .and_then(|s| parse_list(s).ok());
    let keep_current = |incoming: &mut StationSecrets| {
        for slot in [&mut incoming.station_key, &mut incoming.station_key_old] {
            if let Some(s) = slot.as_mut() {
                s.zeroize();
            }
        }
        incoming.station_key = current.station_key.clone();
        incoming.station_key_old = current.station_key_old.clone();
    };
    // Aktueller Stand nicht lesbar: nichts zusammenführen, nur Fehlendes
    // aus dem aktuellen Stand ergänzen.
    let (Ok(cur_key), Ok(cur_old)) = (cur_key.transpose(), cur_old.transpose()) else {
        if in_key.is_none() {
            if let Some(s) = incoming.station_key.as_mut() {
                s.zeroize();
            }
            incoming.station_key = current.station_key.clone();
        }
        if in_old.is_none() {
            if let Some(s) = incoming.station_key_old.as_mut() {
                s.zeroize();
            }
            incoming.station_key_old = current.station_key_old.clone();
        }
        return;
    };
    let cur_old = cur_old.unwrap_or_default();
    let predecessors: Vec<Option<[u8; 32]>> = cur_old.iter().map(StoredKey::public).collect();
    let mut list = in_old.unwrap_or_default();
    for k in cur_old {
        push_unique(&mut list, k);
    }
    let active = match (in_key, cur_key) {
        (None, cur) => cur,
        (Some(inc), None) => Some(inc),
        (Some(inc), Some(cur)) => {
            let pk = inc.public();
            if pk == cur.public() {
                // Derselbe Schlüssel: der aktuelle Stand (Zeit, Nachweis) gilt.
                Some(cur)
            } else if pk.is_some() && predecessors.contains(&pk) {
                // Vorgänger aus einer älteren Sicherung: nie wieder aktiv.
                push_unique(&mut list, inc.retired());
                Some(cur)
            } else {
                push_unique(&mut list, cur.retired());
                Some(inc)
            }
        }
    };
    if let Some(a) = &active {
        let pk = a.public();
        list.retain(|k| k.public() != pk);
    }
    let (Ok(key), Ok(old)) = (
        active.as_ref().map(StoredKey::to_json).transpose(),
        list_json(&list),
    ) else {
        // Nie einen lesbaren eigenen Schlüssel verlieren.
        keep_current(incoming);
        return;
    };
    for slot in [&mut incoming.station_key, &mut incoming.station_key_old] {
        if let Some(s) = slot.as_mut() {
            s.zeroize();
        }
    }
    incoming.station_key = key.map(|k| k.to_string());
    incoming.station_key_old = (!list.is_empty()).then(|| old.to_string());
}

// ---------------------------------------------------------------------------
// Export/Import `.hamterm-key` (9.10)

#[derive(Serialize, Deserialize)]
struct Kdf {
    m: u32,
    t: u32,
    p: u32,
}

#[derive(Serialize, Deserialize)]
struct KeyFile {
    v: u8,
    call: String,
    kdf: Kdf,
    salt: String,
    nonce: String,
    ct: String,
}

/// Schlüsseldatei ohne Passwort (Version 2): Seed und öffentlicher
/// Schlüssel im Klartext; die Datei ist wie ein Haustürschlüssel zu verwahren.
#[derive(Serialize, Deserialize)]
struct PlainKeyFile {
    v: u8,
    call: String,
    sk: String,
    pk: String,
}

impl Drop for PlainKeyFile {
    fn drop(&mut self) {
        self.sk.zeroize();
    }
}

/// Nur die Version (zum Unterscheiden der Formate).
#[derive(Deserialize)]
struct FileVersion {
    v: u8,
}

fn aad(call: &str, (m, t, p): (u32, u32, u32)) -> Vec<u8> {
    let mut a = Vec::with_capacity(AAD_CTX.len() + 2 + call.len() + 12);
    a.extend_from_slice(AAD_CTX);
    a.push(FILE_VERSION);
    a.push(call.len() as u8);
    a.extend_from_slice(call.as_bytes());
    a.extend_from_slice(&m.to_be_bytes());
    a.extend_from_slice(&t.to_be_bytes());
    a.extend_from_slice(&p.to_be_bytes());
    a
}

fn derive(
    password: &str,
    salt: &[u8],
    (m, t, p): (u32, u32, u32),
) -> Result<Zeroizing<[u8; 32]>, String> {
    let params = Params::new(m, t, p, Some(32)).map_err(|_| MSG_BAD_FILE.to_string())?;
    let mut out = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), salt, out.as_mut())
        .map_err(|_| MSG_BAD_FILE.to_string())?;
    Ok(out)
}

/// Prüft das Export-Passwort (mindestens [`MIN_PASSWORD`] Zeichen).
pub fn check_password(password: &str) -> Result<(), String> {
    if password.chars().count() < MIN_PASSWORD {
        return Err(format!(
            "Passwort zu kurz (mindestens {MIN_PASSWORD} Zeichen)"
        ));
    }
    Ok(())
}

/// Inhalt einer `.hamterm-key`-Datei: Schlüssel mit dem Passwort
/// verschlüsselt (Argon2id + ChaCha20-Poly1305).
pub fn export(key: &StationKey, call: &str, password: &str) -> Result<Vec<u8>, String> {
    check_password(password)?;
    let call = base(call)?;
    let mut salt = [0u8; SALT_LEN];
    let mut nonce = [0u8; NONCE_LEN];
    OsRng.fill_bytes(&mut salt);
    OsRng.fill_bytes(&mut nonce);
    let k = derive(password, &salt, KDF)?;
    let mut plain = Zeroizing::new([0u8; 64]);
    plain[..32].copy_from_slice(key.to_bytes().as_slice());
    plain[32..].copy_from_slice(&key.public());
    let ct = ChaCha20Poly1305::new(Key::from_slice(k.as_slice()))
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: plain.as_slice(),
                aad: &aad(&call, KDF),
            },
        )
        .map_err(|_| "Schlüssel nicht schützbar".to_string())?;
    let file = KeyFile {
        v: FILE_VERSION,
        call,
        kdf: Kdf {
            m: KDF.0,
            t: KDF.1,
            p: KDF.2,
        },
        salt: B64.encode(salt),
        nonce: B64.encode(nonce),
        ct: B64.encode(ct),
    };
    serde_json::to_vec(&file).map_err(|_| "Schlüssel nicht exportierbar".to_string())
}

/// Inhalt einer `.hamterm-key`-Datei ohne Passwort.
pub fn export_plain(key: &StationKey, call: &str) -> Result<Zeroizing<Vec<u8>>, String> {
    let file = PlainKeyFile {
        v: FILE_VERSION_PLAIN,
        call: base(call)?,
        sk: B64.encode(key.to_bytes().as_slice()),
        pk: B64.encode(key.public()),
    };
    serde_json::to_vec(&file)
        .map(Zeroizing::new)
        .map_err(|_| "Schlüssel nicht exportierbar".to_string())
}

/// Ist die Schlüsseldatei mit Passwort geschützt?
pub fn is_protected(bytes: &[u8]) -> Result<bool, String> {
    if bytes.len() > MAX_KEY_FILE {
        return Err(MSG_BAD_FILE.into());
    }
    let f: FileVersion = serde_json::from_slice(bytes).map_err(|_| MSG_BAD_FILE.to_string())?;
    match f.v {
        FILE_VERSION => Ok(true),
        FILE_VERSION_PLAIN => Ok(false),
        v => Err(format!("Schlüsseldatei-Version {v} nicht unterstützt")),
    }
}

fn decode_exact<const N: usize>(s: &str) -> Result<[u8; N], String> {
    B64.decode(s)
        .ok()
        .and_then(|v| v.try_into().ok())
        .ok_or_else(|| MSG_BAD_FILE.to_string())
}

/// Liest eine `.hamterm-key`-Datei. Das Rufzeichen der Datei muss das
/// eigene (ohne SSID) sein. Liefert Rufzeichen und Schlüssel. Ohne
/// Passwort geschützte Dateien brauchen keins (`password` wird ignoriert).
pub fn import(
    bytes: &[u8],
    password: Option<&str>,
    own_call: &str,
) -> Result<(String, StationKey), String> {
    let own = base(own_call)?;
    let (call, key) = read_key_file(bytes, password)?;
    if call != own {
        return Err(format!(
            "Schlüssel gehört zu {call}, nicht zum eigenen Rufzeichen {own}"
        ));
    }
    Ok((call, key))
}

/// Liest eine Schlüsseldatei beider Versionen; Rufzeichen und Schlüssel.
pub fn read_key_file(bytes: &[u8], password: Option<&str>) -> Result<(String, StationKey), String> {
    if !is_protected(bytes)? {
        let f: PlainKeyFile =
            serde_json::from_slice(bytes).map_err(|_| MSG_BAD_FILE.to_string())?;
        if normalize_call(&f.call).ok().as_deref() != Some(f.call.as_str()) {
            return Err(MSG_BAD_FILE.into());
        }
        let seed: Zeroizing<[u8; 32]> = Zeroizing::new(decode_exact(&f.sk)?);
        let pk: [u8; 32] = decode_exact(&f.pk)?;
        let key = StationKey::from_bytes(&seed);
        if key.public() != pk {
            return Err(MSG_BAD_FILE.into());
        }
        return Ok((f.call.clone(), key));
    }
    let password = password
        .filter(|p| !p.is_empty())
        .ok_or_else(|| MSG_NEED_PW.to_string())?;
    let f: KeyFile = serde_json::from_slice(bytes).map_err(|_| MSG_BAD_FILE.to_string())?;
    if f.v != FILE_VERSION {
        return Err(format!("Schlüsseldatei-Version {} nicht unterstützt", f.v));
    }
    if normalize_call(&f.call).ok().as_deref() != Some(f.call.as_str()) {
        return Err(MSG_BAD_FILE.into());
    }
    let params = (f.kdf.m, f.kdf.t, f.kdf.p);
    let ok = |v: u32, min: u32, max: u32| (min..=max).contains(&v);
    if !ok(params.0, KDF.0, KDF_MAX.0)
        || !ok(params.1, KDF.1, KDF_MAX.1)
        || !ok(params.2, KDF.2, KDF_MAX.2)
    {
        return Err(MSG_BAD_FILE.into());
    }
    let salt: [u8; SALT_LEN] = decode_exact(&f.salt)?;
    let nonce: [u8; NONCE_LEN] = decode_exact(&f.nonce)?;
    let ct: [u8; CT_LEN] = decode_exact(&f.ct)?;
    let k = derive(password, &salt, params)?;
    let plain = ChaCha20Poly1305::new(Key::from_slice(k.as_slice()))
        .decrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: &ct,
                aad: &aad(&f.call, params),
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| MSG_WRONG_PW.to_string())?;
    let mut seed = Zeroizing::new([0u8; 32]);
    seed.copy_from_slice(&plain[..32]);
    let key = StationKey::from_bytes(&seed);
    if key.public()[..] != plain[32..] {
        return Err(MSG_WRONG_PW.into());
    }
    Ok((f.call.clone(), key))
}

/// Fingerabdruck als Bytes (für Vergleiche in Tests und Aufrufern).
pub fn key_fingerprint(key: &StationKey) -> [u8; FP_LEN] {
    fingerprint(&key.public())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hmode::sec::verify_keychange;
    use crate::vault::{KeyProtector, UnprotectError};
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

    const PW: &str = "geheim-123";
    const DAY: i64 = 86_400_000;

    #[test]
    fn key_created_once_per_base_call() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        let a = ensure_at(&mut v, "OE2WAO-1", 1000).unwrap();
        let b = ensure_at(&mut v, "oe2wao-8", 2000).unwrap();
        assert_eq!(a.public(), b.public());
        // Nach dem Neuöffnen derselbe Schlüssel, Erzeugungszeit bleibt.
        let mut v2 = vault(d.path());
        assert_eq!(
            ensure_station_key(&mut v2, "OE2WAO").unwrap().public(),
            a.public()
        );
        let info = key_info(&mut v2, "OE2WAO-3").unwrap().unwrap();
        assert_eq!(info.created_ms, 1000);
        assert_eq!(info.fingerprint, fingerprint_text(&a.public()));
        // Ohne SSID gespeichert, nicht unter OE2WAO-1.
        assert!(v2.get("OE2WAO", SecretKind::StationKey).unwrap().is_some());
        assert!(v2
            .get("OE2WAO-1", SecretKind::StationKey)
            .unwrap()
            .is_none());
    }

    #[test]
    fn station_key_from_secret_reads_vault_value() {
        // Engine liest den Tresorwert über `Credentials` (ohne Entsperren).
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        let old = ensure_at(&mut v, "OE2WAO", 1000).unwrap();
        let (new, kc) = rotate_at(&mut v, "OE2WAO", 10 * DAY).unwrap();
        let secret = v.get("OE2WAO", SecretKind::StationKey).unwrap().unwrap();
        let (k, got) = station_key_from_secret(&secret, 10 * DAY + 1).unwrap();
        assert_eq!(k.public(), new.public());
        assert_eq!(got, Some(kc));
        assert_ne!(k.public(), old.public());
        // Nach 30 Tagen kein Nachweis mehr.
        let (_, got) = station_key_from_secret(&secret, 40 * DAY + 1).unwrap();
        assert_eq!(got, None);
        assert!(station_key_from_secret("kein json", 0).is_err());
    }

    #[test]
    fn call_change_makes_new_key_and_keeps_old_call_key() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        let a = ensure_station_key(&mut v, "OE2WAO").unwrap();
        let b = ensure_station_key(&mut v, "OE2XYZ-2").unwrap();
        assert_ne!(a.public(), b.public());
        assert_eq!(
            station_key(&mut v, "OE2WAO").unwrap().unwrap().public(),
            a.public()
        );
    }

    #[test]
    fn unavailable_vault_is_error() {
        let d = tempfile::tempdir().unwrap();
        let mut v = Vault::new(d.path().to_path_buf(), Box::new(NoProtector));
        assert!(ensure_station_key(&mut v, "OE2WAO").is_err());
        assert!(station_key(&mut v, "OE2WAO").unwrap().is_none());
    }

    #[test]
    fn station_key_kinds_not_reachable_from_ui() {
        // Die Oberfläche übergibt `kind` als Text: die Schlüsselarten
        // lassen sich nicht angeben (kein Auslesen über reveal_station_secret).
        for s in ["\"stationkey\"", "\"stationkeyold\"", "\"StationKey\""] {
            assert!(serde_json::from_str::<SecretKind>(s).is_err(), "{s}");
        }
        assert!(serde_json::from_str::<SecretKind>("\"login\"").is_ok());
    }

    #[test]
    fn station_key_survives_station_rename_and_remove() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        let a = ensure_station_key(&mut v, "OE2WAO").unwrap();
        v.set("OE2WAO", SecretKind::Login, Some("pw")).unwrap();
        v.rename("OE2WAO", "OE2XYZ").unwrap();
        assert_eq!(
            station_key(&mut v, "OE2WAO").unwrap().unwrap().public(),
            a.public()
        );
        assert!(station_key(&mut v, "OE2XYZ").unwrap().is_none());
        v.set("OE2WAO", SecretKind::Sysop, Some("s")).unwrap();
        v.remove("OE2WAO").unwrap();
        assert!(station_key(&mut v, "OE2WAO").unwrap().is_some());
        assert_eq!(v.status("OE2WAO").unwrap(), (false, false, false));
    }

    #[test]
    fn export_import_roundtrip() {
        let key = StationKey::generate();
        let bytes = export(&key, "OE2WAO-8", PW).unwrap();
        let (call, back) = import(&bytes, Some(PW), "oe2wao-3").unwrap();
        assert_eq!(call, "OE2WAO");
        assert_eq!(back.public(), key.public());
        assert_eq!(back.to_bytes(), key.to_bytes());
    }

    #[test]
    fn plain_key_file_roundtrip_and_checks() {
        let key = StationKey::generate();
        let bytes = export_plain(&key, "OE2WAO-8").unwrap();
        let s = std::str::from_utf8(&bytes).unwrap();
        assert!(s.starts_with("{\"v\":2,\"call\":\"OE2WAO\",\"sk\":"), "{s}");
        assert!(!is_protected(&bytes).unwrap());
        assert!(is_protected(&export(&key, "OE2WAO", PW).unwrap()).unwrap());
        // Ohne Passwort lesbar, ein angegebenes Passwort stört nicht.
        for pw in [None, Some(""), Some(PW)] {
            let (call, back) = import(&bytes, pw, "oe2wao").unwrap();
            assert_eq!(call, "OE2WAO");
            assert_eq!(back.to_bytes(), key.to_bytes());
        }
        assert!(import(&bytes, None, "OE2XYZ")
            .unwrap_err()
            .starts_with("Schlüssel gehört zu OE2WAO"));
        // Geschützte Datei ohne Passwort: klare Meldung.
        let prot = export(&key, "OE2WAO", PW).unwrap();
        assert_eq!(import(&prot, None, "OE2WAO").unwrap_err(), MSG_NEED_PW);
        // Öffentlicher Schlüssel passt nicht: ungültig.
        let mut j: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        j["pk"] = B64.encode(StationKey::generate().public()).into();
        assert_eq!(
            import(&serde_json::to_vec(&j).unwrap(), None, "OE2WAO").unwrap_err(),
            MSG_BAD_FILE
        );
        for n in 0..bytes.len() {
            assert!(import(&bytes[..n], None, "OE2WAO").is_err());
        }
    }

    #[test]
    fn backup_key_never_reactivates_old_one() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        let first = ensure_station_key(&mut v, "OE2WAO").unwrap();
        let (second, _) = rotate(&mut v, "OE2WAO").unwrap();
        // Alter Schlüssel aus einer früheren Sicherung: aktueller bleibt.
        assert!(!install_from_backup(&mut v, "OE2WAO", &first).unwrap());
        assert_eq!(
            station_key(&mut v, "OE2WAO").unwrap().unwrap().public(),
            second.public()
        );
        // Fremder (neuer) Schlüssel wird aktiv, der bisherige alt.
        let other = StationKey::generate();
        assert!(install_from_backup(&mut v, "OE2WAO", &other).unwrap());
        assert_eq!(
            station_key(&mut v, "OE2WAO").unwrap().unwrap().public(),
            other.public()
        );
    }

    #[test]
    fn key_file_format() {
        let key = StationKey::generate();
        let bytes = export(&key, "OE2WAO", PW).unwrap();
        let s = std::str::from_utf8(&bytes).unwrap();
        assert!(
            s.starts_with("{\"v\":1,\"call\":\"OE2WAO\",\"kdf\":{\"m\":"),
            "{s}"
        );
        let j: serde_json::Value = serde_json::from_str(s).unwrap();
        assert_eq!(B64.decode(j["salt"].as_str().unwrap()).unwrap().len(), 16);
        assert_eq!(B64.decode(j["nonce"].as_str().unwrap()).unwrap().len(), 12);
        assert_eq!(B64.decode(j["ct"].as_str().unwrap()).unwrap().len(), 80);
        // Base64 mit `=` (RFC 4648).
        assert!(j["salt"].as_str().unwrap().ends_with("=="));
        // Kein Schlüsselmaterial im Klartext.
        let sk = key.to_bytes();
        assert!(!s.contains(&B64.encode(sk.as_slice())));
        assert!(!s.contains(&B64.encode(key.public())));
        // Rufzeichen und KDF-Parameter sind über AAD gebunden.
        let mut j2 = j.clone();
        j2["call"] = "OE2XYZ".into();
        let err = import(&serde_json::to_vec(&j2).unwrap(), Some(PW), "OE2XYZ").unwrap_err();
        assert_eq!(err, MSG_WRONG_PW);
        let mut j3 = j.clone();
        j3["kdf"]["t"] = 2.into();
        assert!(import(&serde_json::to_vec(&j3).unwrap(), Some(PW), "OE2WAO").is_err());
    }

    #[test]
    fn key_file_aad_bytes() {
        let a = aad("OE2WAO", (65536, 3, 1));
        let mut want = b"hamterm-key-v1".to_vec();
        want.extend_from_slice(&[1, 6]);
        want.extend_from_slice(b"OE2WAO");
        want.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 3, 0, 0, 0, 1]);
        assert_eq!(a, want);
    }

    #[test]
    fn wrong_password_fails() {
        let key = StationKey::generate();
        let bytes = export(&key, "OE2WAO", PW).unwrap();
        let err = import(&bytes, Some("anderes-pw"), "OE2WAO").unwrap_err();
        assert_eq!(err, "Passwort falsch oder Datei beschädigt");
        assert!(!err.contains(PW));
    }

    #[test]
    fn import_other_call_rejected() {
        let key = StationKey::generate();
        let bytes = export(&key, "OE2XYZ", PW).unwrap();
        let err = import(&bytes, Some(PW), "OE2WAO").unwrap_err();
        assert!(err.starts_with("Schlüssel gehört zu OE2XYZ"), "{err}");
    }

    #[test]
    fn short_password_rejected() {
        let key = StationKey::generate();
        let err = export(&key, "OE2WAO", "1234567").unwrap_err();
        assert!(err.contains("mindestens 8"), "{err}");
        // 8 Zeichen (auch mehrbytige) genügen.
        assert!(export(&key, "OE2WAO", "äöüßäöüß").is_ok());
    }

    #[test]
    fn import_rejects_bad_files() {
        let key = StationKey::generate();
        let good = export(&key, "OE2WAO", PW).unwrap();
        let j: serde_json::Value = serde_json::from_slice(&good).unwrap();
        let bad = |f: &dyn Fn(&mut serde_json::Value)| {
            let mut x = j.clone();
            f(&mut x);
            import(&serde_json::to_vec(&x).unwrap(), Some(PW), "OE2WAO").unwrap_err()
        };
        assert!(bad(&|x| x["v"] = 3.into()).contains("Version 3"));
        // Version 2 (ohne Passwort) mit Feldern von Version 1: ungültig.
        assert_eq!(bad(&|x| x["v"] = 2.into()), MSG_BAD_FILE);
        assert_eq!(bad(&|x| x["call"] = "oe2wao".into()), MSG_BAD_FILE);
        assert_eq!(bad(&|x| x["call"] = "OE2WAO-1".into()), MSG_BAD_FILE);
        assert_eq!(bad(&|x| x["kdf"]["m"] = 262145.into()), MSG_BAD_FILE);
        assert_eq!(bad(&|x| x["kdf"]["t"] = 11.into()), MSG_BAD_FILE);
        assert_eq!(bad(&|x| x["kdf"]["p"] = 5.into()), MSG_BAD_FILE);
        assert_eq!(bad(&|x| x["kdf"]["p"] = 0.into()), MSG_BAD_FILE);
        assert_eq!(bad(&|x| x["salt"] = "AAAA".into()), MSG_BAD_FILE);
        assert_eq!(bad(&|x| x["ct"] = "!!".into()), MSG_BAD_FILE);
        assert_eq!(
            import(b"kein json", Some(PW), "OE2WAO").unwrap_err(),
            MSG_BAD_FILE
        );
        assert_eq!(
            import(&vec![b' '; MAX_KEY_FILE + 1], Some(PW), "OE2WAO").unwrap_err(),
            MSG_BAD_FILE
        );
        // Abgeschnittene Datei: nie Absturz.
        for n in 0..good.len() {
            assert!(import(&good[..n], Some(PW), "OE2WAO").is_err());
        }
    }

    #[test]
    fn rotate_signs_with_old() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        assert_eq!(
            rotate(&mut v, "OE2WAO").unwrap_err(),
            "Noch kein Stationsschlüssel vorhanden"
        );
        let k0 = ensure_at(&mut v, "OE2WAO", 0).unwrap();
        assert!(pending_keychange(&mut v, "OE2WAO", 1).unwrap().is_none());
        let t1 = 100 * DAY;
        let (k1, kc1) = rotate_at(&mut v, "OE2WAO-5", t1).unwrap();
        assert_ne!(k1.public(), k0.public());
        assert!(verify_keychange(&kc1, &k0.public(), "OE2WAO", &k1.public()));
        assert_eq!(
            station_key(&mut v, "OE2WAO").unwrap().unwrap().public(),
            k1.public()
        );
        // Nachweis 30 Tage lang, danach nicht mehr.
        assert_eq!(
            pending_keychange(&mut v, "OE2WAO", t1).unwrap(),
            Some(kc1.clone())
        );
        assert_eq!(
            pending_keychange(&mut v, "OE2WAO", t1 + 30 * DAY - 1).unwrap(),
            Some(kc1)
        );
        assert!(pending_keychange(&mut v, "OE2WAO", t1 + 30 * DAY)
            .unwrap()
            .is_none());
        // Zweiter Wechsel: der direkte Vorgänger unterschreibt, alle alten bleiben.
        let (k2, kc2) = rotate_at(&mut v, "OE2WAO", t1 + 40 * DAY).unwrap();
        assert!(verify_keychange(&kc2, &k1.public(), "OE2WAO", &k2.public()));
        assert!(!verify_keychange(
            &kc2,
            &k0.public(),
            "OE2WAO",
            &k2.public()
        ));
        let old: Vec<[u8; 32]> = old_keys(&mut vault(d.path()), "OE2WAO")
            .unwrap()
            .iter()
            .map(StationKey::public)
            .collect();
        assert_eq!(old, vec![k0.public(), k1.public()]);
        assert_eq!(
            key_info(&mut v, "OE2WAO").unwrap().unwrap().created_ms,
            t1 + 40 * DAY
        );
    }

    #[test]
    fn install_moves_previous_to_old_list() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        let local = ensure_station_key(&mut v, "OE2WAO").unwrap();
        let imported = StationKey::generate();
        install_at(&mut v, "OE2WAO", &imported, 5).unwrap();
        assert_eq!(
            station_key(&mut v, "OE2WAO").unwrap().unwrap().public(),
            imported.public()
        );
        assert!(pending_keychange(&mut v, "OE2WAO", 6).unwrap().is_none());
        let old: Vec<_> = old_keys(&mut v, "OE2WAO")
            .unwrap()
            .iter()
            .map(StationKey::public)
            .collect();
        assert_eq!(old, vec![local.public()]);
        // Gleichen Schlüssel erneut: nichts ändert sich.
        install_at(&mut v, "OE2WAO", &imported, 9).unwrap();
        assert_eq!(key_info(&mut v, "OE2WAO").unwrap().unwrap().created_ms, 5);
        // Früheren wieder einspielen: aus der Liste der alten heraus.
        install_at(&mut v, "OE2WAO", &local, 10).unwrap();
        let old: Vec<_> = old_keys(&mut v, "OE2WAO")
            .unwrap()
            .iter()
            .map(StationKey::public)
            .collect();
        assert_eq!(old, vec![imported.public()]);
    }

    #[test]
    fn restore_keeps_or_retires_current_key() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        v.set("OE2XZR", SecretKind::Login, Some("x")).unwrap();
        let backup_without_key = v.export_all().unwrap();
        let cur = ensure_station_key(&mut v, "OE2WAO").unwrap();
        // Sicherung ohne Schlüssel: der aktuelle bleibt.
        v.replace_all(&backup_without_key).unwrap();
        assert_eq!(
            station_key(&mut v, "OE2WAO").unwrap().unwrap().public(),
            cur.public()
        );
        assert!(v.get("OE2XZR", SecretKind::Login).unwrap().is_some());
        // Sicherung mit anderem Schlüssel: der wird aktuell, der bisherige alt.
        let d2 = tempfile::tempdir().unwrap();
        let mut other = vault(d2.path());
        let theirs = ensure_station_key(&mut other, "OE2WAO").unwrap();
        v.replace_all(&other.export_all().unwrap()).unwrap();
        assert_eq!(
            station_key(&mut v, "OE2WAO").unwrap().unwrap().public(),
            theirs.public()
        );
        let old: Vec<_> = old_keys(&mut v, "OE2WAO")
            .unwrap()
            .iter()
            .map(StationKey::public)
            .collect();
        assert_eq!(old, vec![cur.public()]);
        // Einspielen ersetzt die übrigen Passwörter wie bisher.
        assert!(v.get("OE2XZR", SecretKind::Login).unwrap().is_none());
    }

    #[test]
    fn restore_of_older_backup_keeps_rotated_key() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        let k0 = ensure_station_key(&mut v, "OE2WAO").unwrap();
        let backup_k0 = v.export_all().unwrap();
        let (k1, kc) = rotate_at(&mut v, "OE2WAO", 50 * DAY).unwrap();
        // Ältere Sicherung mit K0: K1 bleibt aktiv samt Nachweis, K0 alt.
        v.replace_all(&backup_k0).unwrap();
        assert_eq!(
            station_key(&mut v, "OE2WAO").unwrap().unwrap().public(),
            k1.public()
        );
        assert_eq!(
            pending_keychange(&mut v, "OE2WAO", 51 * DAY).unwrap(),
            Some(kc)
        );
        let old: Vec<_> = old_keys(&mut v, "OE2WAO")
            .unwrap()
            .iter()
            .map(StationKey::public)
            .collect();
        assert_eq!(old, vec![k0.public()]);
        // Sicherung mit demselben aktuellen Schlüssel: unverändert.
        let backup_k1 = v.export_all().unwrap();
        v.replace_all(&backup_k1).unwrap();
        assert_eq!(
            station_key(&mut v, "OE2WAO").unwrap().unwrap().public(),
            k1.public()
        );
        assert_eq!(old_keys(&mut v, "OE2WAO").unwrap().len(), 1);
    }

    #[test]
    fn restore_with_unreadable_backup_key_keeps_current() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        let cur = ensure_station_key(&mut v, "OE2WAO").unwrap();
        let bad =
            r#"{"version":1,"secrets":{"OE2WAO":{"station_key":"kaputt","station_key_old":"[1"}}}"#;
        v.replace_all(bad).unwrap();
        assert_eq!(
            station_key(&mut v, "OE2WAO").unwrap().unwrap().public(),
            cur.public()
        );
        assert!(old_keys(&mut v, "OE2WAO").unwrap().is_empty());
    }

    #[test]
    fn debug_and_errors_without_key_material() {
        let d = tempfile::tempdir().unwrap();
        let mut v = vault(d.path());
        let k = ensure_station_key(&mut v, "OE2WAO").unwrap();
        let sk = B64.encode(k.to_bytes().as_slice());
        assert!(!format!("{k:?}").contains(&sk));
        assert!(!format!("{v:?}").contains(&sk));
        assert_eq!(key_fingerprint(&k), fingerprint(&k.public()));
    }
}
