//! Dateiformat `.htbak`: ZIP mit `manifest.json`, optional verschlüsselt.
//!
//! Verschlüsselt: `HTBAK1` + Argon2id-Parameter (m, t, p je u32 LE) + Salz
//! (16 B) + Nonce (24 B) + XChaCha20-Poly1305-Chiffrat des ZIP. Kopf,
//! Parameter und Salz sind zusätzliche authentifizierte Daten (AAD).

use std::collections::BTreeMap;
use std::fmt;
use std::io::{Cursor, Read, Write};

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

/// Aktuelle Formatversion im Manifest.
pub const FORMAT: u32 = 1;

const MAGIC: &[u8; 6] = b"HTBAK1";
const ZIP_MAGIC: &[u8; 4] = b"PK\x03\x04";
const MANIFEST: &str = "manifest.json";
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;
/// Kopf + drei Parameter + Salz: wird als AAD authentifiziert.
const AAD_LEN: usize = 6 + 12 + SALT_LEN;
const HEADER_LEN: usize = AAD_LEN + NONCE_LEN;
const KEY_LEN: usize = 32;
/// Obergrenze je ZIP-Eintrag beim Lesen (Schutz vor ZIP-Bomben).
pub(crate) const MAX_ENTRY: u64 = 512 * 1024 * 1024;
/// Obergrenze für die Summe aller entpackten Einträge.
const MAX_TOTAL: u64 = 1024 * 1024 * 1024;
/// Höchstzahl Einträge im ZIP.
const MAX_ENTRIES: usize = 64;

/// Argon2id-Parameter (m in KiB, t, p).
const PROD_PARAMS: (u32, u32, u32) = (65536, 3, 1);
/// Parameter beim Erstellen: im Produktivbetrieb `PROD_PARAMS`.
#[cfg(not(test))]
const PARAMS: (u32, u32, u32) = PROD_PARAMS;
/// Nur in Tests: kleine Parameter, damit die Tests schnell laufen.
#[cfg(test)]
const PARAMS: (u32, u32, u32) = (64, 1, 1);

/// Obergrenzen für Parameter aus einer Datei: m = 256 MiB, t = 6, p = 4.
const MAX_M: u32 = 262144;
const MAX_T: u32 = 6;
const MAX_P: u32 = 4;

/// Sicherungsteil.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    Settings,
    Stations,
    Log,
    /// APRS-Nachrichten (nicht die Rohframes).
    Aprs,
    Secrets,
    /// Eigener Stationsschlüssel (Hauptrufzeichen) als Schlüsseldatei; auch
    /// in Sicherungen ohne Passwort.
    #[serde(rename = "station_key")]
    StationKey,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub app_version: String,
    /// ISO-8601 mit Zeitzone, vom Aufrufer gesetzt.
    pub created: String,
    pub schema_version: i64,
    pub parts: Vec<Part>,
    /// Art der Datei: `None` bei Sicherungen, `Some("call")` bei
    /// Rufzeichen-Dateien (`.hamterm-call`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

/// Entpackter Inhalt: Dateiname -> Inhalt (ohne `manifest.json`).
pub struct Contents {
    pub manifest: Manifest,
    pub files: BTreeMap<String, Zeroizing<Vec<u8>>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Encrypted,
    Plain,
}

#[derive(Debug, PartialEq)]
pub enum FormatError {
    NotABackup,
    WrongPasswordOrDamaged,
    Damaged(String),
    UnsupportedFormat(u32),
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FormatError::NotABackup => write!(f, "keine hamterm-Sicherung"),
            FormatError::WrongPasswordOrDamaged => {
                write!(f, "Passwort falsch oder Datei beschädigt")
            }
            FormatError::Damaged(why) => write!(f, "Sicherung beschädigt: {why}"),
            FormatError::UnsupportedFormat(v) => {
                write!(f, "Sicherungsformat {v} wird nicht unterstützt")
            }
        }
    }
}

impl std::error::Error for FormatError {}

fn damaged(e: impl fmt::Display) -> FormatError {
    FormatError::Damaged(e.to_string())
}

/// Packt Manifest und Dateien in ein ZIP (Deflate).
pub fn pack(c: &Contents) -> Result<Vec<u8>, String> {
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let manifest = serde_json::to_vec_pretty(&c.manifest).map_err(|e| e.to_string())?;
    w.start_file(MANIFEST, opts).map_err(|e| e.to_string())?;
    w.write_all(&manifest).map_err(|e| e.to_string())?;
    for (name, data) in &c.files {
        if name == MANIFEST {
            return Err("Dateiname manifest.json ist reserviert".into());
        }
        w.start_file(name.as_str(), opts)
            .map_err(|e| e.to_string())?;
        w.write_all(data).map_err(|e| e.to_string())?;
    }
    Ok(w.finish().map_err(|e| e.to_string())?.into_inner())
}

/// Liest ein ZIP und prüft das Manifest.
pub fn unpack(zip: &[u8]) -> Result<Contents, FormatError> {
    unpack_with(zip, MAX_ENTRY, MAX_TOTAL, MAX_ENTRIES)
}

fn unpack_with(
    zip: &[u8],
    max_entry: u64,
    max_total: u64,
    max_entries: usize,
) -> Result<Contents, FormatError> {
    const TOO_BIG: &str = "Sicherung zu groß";
    if !zip.starts_with(ZIP_MAGIC) {
        return Err(FormatError::NotABackup);
    }
    let mut ar = zip::ZipArchive::new(Cursor::new(zip)).map_err(damaged)?;
    if ar.len() > max_entries {
        return Err(damaged(TOO_BIG));
    }
    // Vor dem Entpacken: schon die angegebenen Größen müssen ins Budget passen.
    let mut declared: u64 = 0;
    for i in 0..ar.len() {
        let size = ar.by_index_raw(i).map_err(damaged)?.size();
        declared = declared.saturating_add(size);
        if size > max_entry || declared > max_total {
            return Err(damaged(TOO_BIG));
        }
    }
    let mut total: u64 = 0;
    let mut manifest: Option<Vec<u8>> = None;
    let mut files = BTreeMap::new();
    for i in 0..ar.len() {
        let mut entry = ar.by_index(i).map_err(damaged)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        let mut buf = Zeroizing::new(Vec::new());
        // Auch bei falsch angegebener Größe nie über Eintrags- und Gesamtgrenze lesen.
        let allowed = max_entry.min(max_total - total);
        (&mut entry)
            .take(allowed + 1)
            .read_to_end(&mut buf)
            .map_err(damaged)?;
        if buf.len() as u64 > allowed {
            return Err(damaged(TOO_BIG));
        }
        total += buf.len() as u64;
        if name == MANIFEST {
            manifest = Some(buf.to_vec());
        } else {
            files.insert(name, buf);
        }
    }
    let manifest = manifest.ok_or_else(|| damaged("manifest.json fehlt"))?;
    // Zuerst nur das Format lesen: eine neuere Version darf andere Felder haben.
    let value: serde_json::Value = serde_json::from_slice(&manifest).map_err(damaged)?;
    let format = value
        .get("format")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| damaged("Manifest ohne format"))?;
    let format = u32::try_from(format).map_err(|_| damaged("Manifest-Format ungültig"))?;
    if format != FORMAT {
        return Err(FormatError::UnsupportedFormat(format));
    }
    let manifest: Manifest = serde_json::from_value(value).map_err(damaged)?;
    Ok(Contents { manifest, files })
}

fn derive_key(
    password: &str,
    salt: &[u8],
    (m, t, p): (u32, u32, u32),
) -> Result<Zeroizing<[u8; KEY_LEN]>, String> {
    let params = Params::new(m, t, p, Some(KEY_LEN)).map_err(|e| e.to_string())?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    argon
        .hash_password_into(password.as_bytes(), salt, key.as_mut())
        .map_err(|e| e.to_string())?;
    Ok(key)
}

/// Verschlüsselt das ZIP mit einem Passwort.
pub fn encrypt(zip: &[u8], password: &str) -> Result<Vec<u8>, String> {
    encrypt_with(zip, password, PARAMS)
}

fn encrypt_with(zip: &[u8], password: &str, params: (u32, u32, u32)) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(HEADER_LEN + zip.len() + TAG_LEN);
    out.extend_from_slice(MAGIC);
    for v in [params.0, params.1, params.2] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    let mut salt = [0u8; SALT_LEN];
    rand::rngs::OsRng.fill_bytes(&mut salt);
    out.extend_from_slice(&salt);
    let mut nonce = [0u8; NONCE_LEN];
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let key = derive_key(password, &salt, params)?;
    let cipher = XChaCha20Poly1305::new_from_slice(key.as_ref()).map_err(|e| e.to_string())?;
    let ct = cipher
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: zip,
                aad: &out[..AAD_LEN],
            },
        )
        .map_err(|_| "Schützen mit Passwort fehlgeschlagen".to_string())?;
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    Ok(out)
}

/// Entschlüsselt eine verschlüsselte Sicherung zum ZIP.
pub fn decrypt(data: &[u8], password: &str) -> Result<Zeroizing<Vec<u8>>, FormatError> {
    if !data.starts_with(MAGIC) {
        return Err(FormatError::NotABackup);
    }
    if data.len() < HEADER_LEN + TAG_LEN {
        return Err(damaged("Datei zu kurz"));
    }
    let word = |i: usize| u32::from_le_bytes(data[i..i + 4].try_into().expect("4 Bytes"));
    let params = (word(6), word(10), word(14));
    if params.0 > MAX_M || params.1 > MAX_T || params.2 > MAX_P {
        return Err(damaged("unzulässige Schutzparameter"));
    }
    let salt = &data[18..18 + SALT_LEN];
    let nonce = &data[AAD_LEN..HEADER_LEN];
    let key = derive_key(password, salt, params).map_err(damaged)?;
    let cipher = XChaCha20Poly1305::new_from_slice(key.as_ref()).map_err(damaged)?;
    cipher
        .decrypt(
            XNonce::from_slice(nonce),
            Payload {
                msg: &data[HEADER_LEN..],
                aad: &data[..AAD_LEN],
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| FormatError::WrongPasswordOrDamaged)
}

/// Erkennt anhand der ersten Bytes, ob verschlüsselt oder nur gezippt.
pub fn detect(data: &[u8]) -> Result<Kind, FormatError> {
    if data.starts_with(MAGIC) {
        Ok(Kind::Encrypted)
    } else if data.starts_with(ZIP_MAGIC) {
        Ok(Kind::Plain)
    } else {
        Err(FormatError::NotABackup)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Contents {
        let mut files = BTreeMap::new();
        files.insert(
            "settings.toml".to_string(),
            Zeroizing::new(b"a = 1\n".to_vec()),
        );
        files.insert(
            "hamterm.db".to_string(),
            Zeroizing::new(vec![0u8, 1, 2, 255]),
        );
        Contents {
            manifest: Manifest {
                format: FORMAT,
                app_version: "0.2.0".into(),
                created: "2026-11-23T21:01:30+01:00".into(),
                schema_version: 7,
                parts: vec![Part::Settings, Part::Stations],
                kind: None,
            },
            files,
        }
    }

    const PW: &str = "Backup-Passwort-1";

    #[test]
    fn pack_unpack_roundtrip() {
        let c = sample();
        let back = unpack(&pack(&c).unwrap()).unwrap();
        assert_eq!(back.manifest, c.manifest);
        assert_eq!(back.files, c.files);
    }

    #[test]
    fn encrypt_decrypt_roundtrip() {
        let zip = pack(&sample()).unwrap();
        let enc = encrypt(&zip, PW).unwrap();
        assert!(enc.starts_with(b"HTBAK1"));
        assert_eq!(decrypt(&enc, PW).unwrap().as_slice(), zip.as_slice());
    }

    #[test]
    fn wrong_password_is_wrong_password_or_damaged() {
        let enc = encrypt(&pack(&sample()).unwrap(), PW).unwrap();
        assert_eq!(
            decrypt(&enc, "falsch").unwrap_err(),
            FormatError::WrongPasswordOrDamaged
        );
    }

    #[test]
    fn flipped_byte_in_ciphertext_is_wrong_password_or_damaged() {
        let mut enc = encrypt(&pack(&sample()).unwrap(), PW).unwrap();
        let last = enc.len() - 1;
        enc[last] ^= 1;
        assert_eq!(
            decrypt(&enc, PW).unwrap_err(),
            FormatError::WrongPasswordOrDamaged
        );
    }

    #[test]
    fn flipped_byte_in_header_params_fails() {
        let enc = encrypt(&pack(&sample()).unwrap(), PW).unwrap();
        // Veränderungen, die gültig bleiben (m, t, p im Rahmen, Salz, Nonce):
        // genau "falsch oder beschädigt".
        for i in [6usize, 10, 14, 20, 40] {
            let mut bad = enc.clone();
            bad[i] ^= 2;
            assert_eq!(
                decrypt(&bad, PW).unwrap_err(),
                FormatError::WrongPasswordOrDamaged,
                "Byte {i}"
            );
        }
        // t = 0 ist für Argon2 ungültig: eigener Fall, "beschädigt".
        let mut zero_t = enc.clone();
        zero_t[10] ^= 1;
        assert!(matches!(decrypt(&zero_t, PW), Err(FormatError::Damaged(_))));
        // Parameter über den Grenzen: abgelehnt, ohne zu rechnen.
        for (at, v) in [(6usize, 262145u32), (10, 7), (14, 5)] {
            let mut huge = enc.clone();
            huge[at..at + 4].copy_from_slice(&v.to_le_bytes());
            assert!(matches!(decrypt(&huge, PW), Err(FormatError::Damaged(_))));
        }
        // Kopf verändert: keine Sicherung.
        let mut magic = enc.clone();
        magic[0] ^= 1;
        assert_eq!(decrypt(&magic, PW).unwrap_err(), FormatError::NotABackup);
    }

    #[test]
    fn truncated_encrypted_file_is_damaged() {
        let enc = encrypt(&pack(&sample()).unwrap(), PW).unwrap();
        assert!(matches!(
            decrypt(&enc[..HEADER_LEN], PW),
            Err(FormatError::Damaged(_))
        ));
        assert!(matches!(
            decrypt(b"HTBAK1", PW),
            Err(FormatError::Damaged(_))
        ));
    }

    #[test]
    fn production_params_are_pinned() {
        assert_eq!(PROD_PARAMS, (65536, 3, 1));
        let (m, t, p) = PROD_PARAMS;
        assert!(m <= MAX_M && t <= MAX_T && p <= MAX_P);
        assert_eq!((MAX_M, MAX_T, MAX_P), (262144, 6, 4));
        // Datei mit Produktivparametern lässt sich lesen und trägt sie im Kopf.
        let zip = pack(&sample()).unwrap();
        let enc = encrypt_with(&zip, PW, PROD_PARAMS).unwrap();
        assert_eq!(enc[6..10], 65536u32.to_le_bytes());
        assert_eq!(enc[10..14], 3u32.to_le_bytes());
        assert_eq!(enc[14..18], 1u32.to_le_bytes());
        assert_eq!(decrypt(&enc, PW).unwrap().as_slice(), zip.as_slice());
    }

    fn zip_with(n: usize, size: usize) -> Vec<u8> {
        let mut c = sample();
        c.files.clear();
        for i in 0..n {
            c.files
                .insert(format!("f{i}.bin"), Zeroizing::new(vec![b'x'; size]));
        }
        pack(&c).unwrap()
    }

    #[test]
    fn too_many_entries_is_damaged() {
        // 64 Dateien + Manifest = 65 Einträge.
        let zip = zip_with(64, 1);
        assert_eq!(
            unpack(&zip).err(),
            Some(FormatError::Damaged("Sicherung zu groß".into()))
        );
        assert!(unpack(&zip_with(63, 1)).is_ok());
    }

    #[test]
    fn total_size_over_budget_is_damaged() {
        // Je Eintrag 1000 Byte (unter der Eintragsgrenze), zusammen über dem Budget.
        let zip = zip_with(3, 1000);
        let big = FormatError::Damaged("Sicherung zu groß".into());
        assert_eq!(unpack_with(&zip, 2000, 2500, 64).err(), Some(big));
        assert!(unpack_with(&zip, 2000, 5000, 64).is_ok());
        // Eintrag allein zu groß.
        assert!(unpack_with(&zip, 999, 5000, 64).is_err());
    }

    #[test]
    fn detect_kinds() {
        assert_eq!(detect(b"HTBAK1xxxx").unwrap(), Kind::Encrypted);
        assert_eq!(detect(b"PK\x03\x04xxxx").unwrap(), Kind::Plain);
        assert_eq!(detect(b"hallo").unwrap_err(), FormatError::NotABackup);
        assert_eq!(detect(b"").unwrap_err(), FormatError::NotABackup);
    }

    #[test]
    fn unknown_format_rejected() {
        let mut c = sample();
        c.manifest.format = 2;
        assert_eq!(
            unpack(&pack(&c).unwrap()).err(),
            Some(FormatError::UnsupportedFormat(2))
        );
    }

    #[test]
    fn missing_manifest_is_damaged() {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        w.start_file("settings.toml", zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(b"a = 1").unwrap();
        let zip = w.finish().unwrap().into_inner();
        assert!(matches!(unpack(&zip), Err(FormatError::Damaged(_))));
    }

    #[test]
    fn two_encryptions_differ() {
        let zip = pack(&sample()).unwrap();
        let a = encrypt(&zip, PW).unwrap();
        let b = encrypt(&zip, PW).unwrap();
        assert_ne!(a, b);
        // Salz und Nonce (Byte 18..58) sind zufällig.
        assert_ne!(a[18..58], b[18..58]);
    }

    #[test]
    fn display_texts() {
        assert_eq!(
            FormatError::NotABackup.to_string(),
            "keine hamterm-Sicherung"
        );
        assert_eq!(
            FormatError::UnsupportedFormat(2).to_string(),
            "Sicherungsformat 2 wird nicht unterstützt"
        );
    }
}
