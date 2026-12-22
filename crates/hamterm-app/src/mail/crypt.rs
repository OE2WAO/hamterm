//! Verschlüsselte Mail (rein, ohne I/O): Format nach
//! `docs/protokolle/hamterm.md` Abschnitt 9.11.
//!
//! Text der Mail: Kopfzeilen (DE, EN), Leerzeile, `-----BEGIN HAMTERM-----`,
//! base32 (RFC 4648, Großbuchstaben, ohne `=`) in Zeilen à 64 Zeichen,
//! `-----END HAMTERM-----`. Inhalt: Version ‖ Art ‖ (Person: eph X25519 |
//! Gruppe: Kennung ‖ Nonce) ‖ ChaCha20-Poly1305 über Absender-id ‖ Signatur ‖
//! Zeitpunkt ‖ Rufzeichen ‖ Empfänger-Adresse ‖ raw-Deflate(Betreff ‖ 00 ‖ Text).
//!
//! Nur etablierte Bausteine (X25519, HKDF-SHA256, ChaCha20-Poly1305,
//! Ed25519 mit `verify_strict`); Zufall nur aus `OsRng`. Eine Mail trägt nie
//! Schlüssel in den Vertrauensspeicher ein – [`sender_trust`] liest nur.

use std::io::{Read, Write};

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use data_encoding::BASE32_NOPAD;
use ed25519_dalek::{Signature, VerifyingKey};
use hkdf::Hkdf;
use rand::rngs::OsRng;
use rand::RngCore;
use serde::Serialize;
use sha2::Sha256;
use x25519_dalek::{PublicKey as XPublic, StaticSecret};
use zeroize::Zeroizing;

use crate::hmode::sec::{ed_to_x25519_public, group_id, normalize_call, StationKey};
use crate::store::keys::{PeerKey, TrustStatus};

pub const BEGIN: &str = "-----BEGIN HAMTERM-----";
pub const END: &str = "-----END HAMTERM-----";
/// Kopfzeile bis zum Rufzeichen (seit 0.6.4; nennt keine Verschlüsselung).
pub const HEADER_PREFIX: &str = "Secure hamterm message from ";
const HEADER_SUFFIX: &str = ", readable with hamterm";
/// Kopfzeilen älterer Versionen (nur noch gelesen).
const OLD_HEADER_DE_PREFIX: &str = "Verschlüsselte hamterm-Nachricht von ";
const OLD_HEADER_EN_PREFIX: &str = "Encrypted hamterm message from ";
/// Anfang des Betreffs in der Box (7 Bit), dahinter die Mail-ID
/// ([`outer_subject`]). Der echte Betreff liegt verschlüsselt im Inhalt;
/// eine Box darf den Betreff umbenennen, ohne dass etwas verloren geht.
pub const OUTER_SUBJECT_PREFIX: &str = "Secure Message";
/// Betreff älterer Versionen (nur zur Erkennung empfangener Mails).
pub const OLD_OUTER_SUBJECT: &str = "Verschluesselt (hamterm)";
/// Entpackt höchstens so viele Byte (Betreff ‖ 00 ‖ Text).
pub const MAX_UNPACKED: usize = 1 << 20;

const VERSION: u8 = 1;
const KIND_PERSON: u8 = 1;
const KIND_GROUP: u8 = 2;
const LINE: usize = 64;
const SIG_CTX: &[u8] = b"hamterm-mail-v1";
const INFO_PERSON: &[u8] = b"hamterm-mail-v1 person";
const INFO_GROUP: &[u8] = b"hamterm-mail-v1 group";
const AEAD_TAG: usize = 16;
/// Person: Version, Art, eph.
const HEAD_PERSON: usize = 2 + 32;
/// Gruppe: Version, Art, Kennung, Nonce.
const HEAD_GROUP: usize = 2 + 4 + 12;
/// Klartext: id, sig.
const INNER_FIXED: usize = 32 + 64;
const MAX_ADDRESS: usize = 32;

/// Was verschlüsselt wird; Rufzeichen und Adresse werden genormt
/// (Großbuchstaben, ohne SSID).
#[derive(Clone, Copy, Debug)]
pub struct Letter<'a> {
    pub sender_call: &'a str,
    /// Empfänger-Rufzeichen bzw. Rubrik.
    pub address: &'a str,
    /// Unix-Sekunden.
    pub timestamp: u32,
    pub subject: &'a str,
    pub text: &'a str,
}

/// Art des Umschlags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Person,
    /// Gruppe mit Kennung (4 Byte).
    Group([u8; 4]),
}

/// Fehler beim Lesen; `Display` ist der Text für die Anzeige (DE), die
/// Oberfläche übersetzt nach dem Code (`snake_case`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenError {
    Malformed,
    NewerVersion,
    NotForThisKey,
    GroupKeyMissing,
    BadSignature,
    TooLarge,
    /// Eigener Stationsschlüssel nicht lesbar (Passwortspeicher).
    KeyUnavailable,
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            OpenError::Malformed => "Geschützte Nachricht beschädigt",
            OpenError::NewerVersion => "Nachricht einer neueren hamterm-Fassung",
            OpenError::NotForThisKey => "Nicht für diesen Schlüssel",
            OpenError::GroupKeyMissing => "Gruppenschlüssel fehlt",
            OpenError::BadSignature => "Absender nicht bestätigt",
            OpenError::TooLarge => "Nachricht zu groß (entpackt über 1 MB)",
            OpenError::KeyUnavailable => "Stationsschlüssel nicht verfügbar",
        })
    }
}

impl std::error::Error for OpenError {}

/// Geöffnete, signaturgeprüfte Nachricht.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opened {
    pub kind: Target,
    pub sender_id: [u8; 32],
    /// Signiertes Rufzeichen des Absenders (Format 9.1).
    pub sender_call: String,
    /// Signierte Empfänger-Adresse.
    pub address: String,
    /// Signierter Zeitpunkt (Unix-Sekunden).
    pub timestamp: u32,
    pub subject: String,
    pub text: String,
}

/// Status des Absenders aus dem Vertrauensspeicher (nur gelesen).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SenderTrust {
    Confirmed,
    Unconfirmed,
    /// Schlüssel strittig/ersetzt oder Rufzeichen mit anderem Schlüssel bekannt.
    Disputed,
    /// Rufzeichen unbekannt.
    Unknown,
}

/// Hinweise beim Lesen (Abweichungen von den signierten Angaben).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Hint {
    /// Absender der Box (From, ohne SSID) ≠ signiertes Rufzeichen.
    FromMismatch { from: String },
    /// Rufzeichen der Kopfzeile ≠ signiertes Rufzeichen.
    HeaderMismatch { header: String },
    /// Tatsächliche Empfänger-Adresse ≠ signierte.
    AddressMismatch { actual: String },
}

/// Warum an eine Person nicht verschlüsselt werden kann.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyChoiceError {
    /// Kein (nicht ersetzter) Schlüssel des Rufzeichens bekannt.
    NoKey,
    /// Ein Schlüssel des Rufzeichens ist strittig: erst entscheiden.
    Disputed,
}

// ---------------------------------------------------------------------------
// Versiegeln

/// Mail an eine Person (Empfänger-`id` = öffentlicher Ed25519-Schlüssel).
/// Jeder Aufruf erzeugt einen neuen flüchtigen Schlüssel; ein gespeicherter
/// Umschlag wird nie neu verschlüsselt, sondern unverändert wiederholt.
pub fn seal_person(
    sender: &StationKey,
    letter: &Letter,
    recipient_id: &[u8; 32],
) -> Result<String, String> {
    let packed = pack(letter)?;
    let eph = StaticSecret::random_from_rng(OsRng);
    let env = seal_person_with(sender, letter, recipient_id, eph, &packed)?;
    Ok(armour(&env, &normalize_call(letter.sender_call)?))
}

/// Mail mit Gruppenschlüssel `group` (Zufallsnonce je Nachricht).
pub fn seal_group(
    sender: &StationKey,
    letter: &Letter,
    group: &[u8; 32],
) -> Result<String, String> {
    let packed = pack(letter)?;
    let mut nonce = [0u8; 12];
    OsRng.fill_bytes(&mut nonce);
    let env = seal_group_with(sender, letter, group, nonce, &packed)?;
    Ok(armour(&env, &normalize_call(letter.sender_call)?))
}

/// Person mit festem eph und schon gepacktem Inhalt (Referenzwerte).
pub(super) fn seal_person_with(
    sender: &StationKey,
    letter: &Letter,
    recipient_id: &[u8; 32],
    eph: StaticSecret,
    packed: &[u8],
) -> Result<Vec<u8>, String> {
    let tail = build_tail(letter, packed)?;
    person_envelope(recipient_id, eph, |r| inner(sender, KIND_PERSON, r, &tail))
}

/// Gruppe mit fester Nonce und schon gepacktem Inhalt (Referenzwerte).
pub(super) fn seal_group_with(
    sender: &StationKey,
    letter: &Letter,
    group: &[u8; 32],
    nonce: [u8; 12],
    packed: &[u8],
) -> Result<Vec<u8>, String> {
    let tail = build_tail(letter, packed)?;
    group_envelope(group, nonce, |r| inner(sender, KIND_GROUP, r, &tail))
}

/// raw-Deflate von Betreff ‖ 00 ‖ Text (höchstens [`MAX_UNPACKED`]).
fn pack(letter: &Letter) -> Result<Vec<u8>, String> {
    if letter.subject.contains('\0') {
        return Err("Betreff ungültig".into());
    }
    let len = letter.subject.len() + 1 + letter.text.len();
    if len > MAX_UNPACKED {
        return Err("Text zu lang (höchstens 1 MB)".into());
    }
    let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
    enc.write_all(letter.subject.as_bytes())
        .and_then(|_| enc.write_all(&[0]))
        .and_then(|_| enc.write_all(letter.text.as_bytes()))
        .map_err(|e| e.to_string())?;
    enc.finish().map_err(|e| e.to_string())
}

/// Großbuchstaben, ohne SSID (`-0` … `-15`), sonst unverändert.
fn norm_address(s: &str) -> String {
    let up = s.trim().to_ascii_uppercase();
    match up.rsplit_once('-') {
        Some((base, ssid))
            if !base.is_empty()
                && (1..=2).contains(&ssid.len())
                && ssid.bytes().all(|b| b.is_ascii_digit()) =>
        {
            base.to_string()
        }
        _ => up,
    }
}

fn valid_address(a: &str) -> bool {
    (1..=MAX_ADDRESS).contains(&a.len())
        && a.bytes()
            .all(|b| b.is_ascii_graphic() && !b.is_ascii_lowercase())
}

/// Klartext ab Offset 96: Zeitpunkt, Rufzeichen, Adresse, Gepacktes.
fn build_tail(letter: &Letter, packed: &[u8]) -> Result<Vec<u8>, String> {
    let call = normalize_call(letter.sender_call)?;
    let address = norm_address(letter.address);
    if !valid_address(&address) {
        return Err(format!(
            "Empfänger „{}“ ungültig für Verschlüsselung",
            letter.address.trim()
        ));
    }
    let mut t = Vec::with_capacity(4 + 2 + call.len() + address.len() + packed.len());
    t.extend_from_slice(&letter.timestamp.to_be_bytes());
    t.push(call.len() as u8);
    t.extend_from_slice(call.as_bytes());
    t.push(address.len() as u8);
    t.extend_from_slice(address.as_bytes());
    t.extend_from_slice(packed);
    Ok(t)
}

fn signed_message(kind: u8, r: &[u8], tail: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(SIG_CTX.len() + 2 + r.len() + tail.len());
    m.extend_from_slice(SIG_CTX);
    m.push(VERSION);
    m.push(kind);
    m.extend_from_slice(r);
    m.extend_from_slice(tail);
    m
}

/// id ‖ sig ‖ tail, Signatur über Kontext, Version, Art, `R` und tail.
fn inner(sender: &StationKey, kind: u8, r: &[u8], tail: &[u8]) -> Vec<u8> {
    let sig = sender.sign(&signed_message(kind, r, tail));
    let mut pt = Vec::with_capacity(INNER_FIXED + tail.len());
    pt.extend_from_slice(&sender.public());
    pt.extend_from_slice(&sig);
    pt.extend_from_slice(tail);
    pt
}

fn hkdf32(salt: &[u8], ikm: &[u8], info: &[u8]) -> Zeroizing<[u8; 32]> {
    let mut out = Zeroizing::new([0u8; 32]);
    // 32 Byte liegen immer im zulässigen Bereich von HKDF-SHA256.
    let _ = Hkdf::<Sha256>::new(Some(salt), ikm).expand(info, out.as_mut());
    out
}

fn person_key(eph: &[u8; 32], recipient_id: &[u8; 32], dh: &[u8; 32]) -> Zeroizing<[u8; 32]> {
    let mut salt = [0u8; 64];
    salt[..32].copy_from_slice(eph);
    salt[32..].copy_from_slice(recipient_id);
    hkdf32(&salt, dh, INFO_PERSON)
}

fn group_mail_key(group: &[u8; 32]) -> Zeroizing<[u8; 32]> {
    hkdf32(&group_id(group), group, INFO_GROUP)
}

fn aead_seal(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], pt: &[u8]) -> Result<Vec<u8>, String> {
    ChaCha20Poly1305::new(Key::from_slice(key))
        .encrypt(Nonce::from_slice(nonce), Payload { msg: pt, aad })
        .map_err(|_| "Verschlüsseln fehlgeschlagen".to_string())
}

fn aead_open(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], ct: &[u8]) -> Option<Vec<u8>> {
    ChaCha20Poly1305::new(Key::from_slice(key))
        .decrypt(Nonce::from_slice(nonce), Payload { msg: ct, aad })
        .ok()
}

/// Umschlag an eine Person; `build` erhält `R` = id_Empfänger ‖ eph.
fn person_envelope(
    recipient_id: &[u8; 32],
    eph: StaticSecret,
    build: impl FnOnce(&[u8]) -> Vec<u8>,
) -> Result<Vec<u8>, String> {
    let rx = XPublic::from(ed_to_x25519_public(recipient_id)?);
    let eph_pub = XPublic::from(&eph).to_bytes();
    let dh = eph.diffie_hellman(&rx);
    if !dh.was_contributory() {
        return Err("Schlüssel des Empfängers ungültig".into());
    }
    let key = person_key(&eph_pub, recipient_id, dh.as_bytes());
    let mut env = Vec::with_capacity(HEAD_PERSON);
    env.extend_from_slice(&[VERSION, KIND_PERSON]);
    env.extend_from_slice(&eph_pub);
    let mut r = [0u8; 64];
    r[..32].copy_from_slice(recipient_id);
    r[32..].copy_from_slice(&eph_pub);
    let ct = aead_seal(&key, &[0u8; 12], &env, &build(&r))?;
    env.extend_from_slice(&ct);
    Ok(env)
}

/// Umschlag mit Gruppenschlüssel; `build` erhält `R` = Kennung ‖ Nonce.
fn group_envelope(
    group: &[u8; 32],
    nonce: [u8; 12],
    build: impl FnOnce(&[u8]) -> Vec<u8>,
) -> Result<Vec<u8>, String> {
    let key = group_mail_key(group);
    let mut env = Vec::with_capacity(HEAD_GROUP);
    env.extend_from_slice(&[VERSION, KIND_GROUP]);
    env.extend_from_slice(&group_id(group));
    env.extend_from_slice(&nonce);
    let ct = aead_seal(&key, &nonce, &env, &build(&env[2..]))?;
    env.extend_from_slice(&ct);
    Ok(env)
}

/// Kopfzeilen und Rüstung.
fn armour(env: &[u8], call: &str) -> String {
    let b32 = BASE32_NOPAD.encode(env);
    let mut s = format!("{HEADER_PREFIX}{call}{HEADER_SUFFIX}\n\n{BEGIN}\n");
    for chunk in b32.as_bytes().chunks(LINE) {
        // base32 ist reines ASCII.
        s.push_str(std::str::from_utf8(chunk).unwrap_or(""));
        s.push('\n');
    }
    s.push_str(END);
    s.push('\n');
    s
}

// ---------------------------------------------------------------------------
// Lesen

/// Mail-ID eines Umschlags: 8 Hex-Zeichen aus SHA-256 der Umschlag-Bytes,
/// z. B. `7F3A-91C2`. Eindeutig je Mail, verrät weder Absender noch Zeit.
pub fn mail_id(env: &[u8]) -> String {
    use sha2::Digest;
    let h = Sha256::digest(env);
    format!("{:02X}{:02X}-{:02X}{:02X}", h[0], h[1], h[2], h[3])
}

/// Betreff in der Box für eine gerüstete Mail: „Secure Message 7F3A-91C2“;
/// ohne lesbaren Umschlag nur „Secure Message“.
pub fn outer_subject(armoured: &str) -> String {
    match find_envelope(armoured) {
        Some(Ok(env)) => format!("{OUTER_SUBJECT_PREFIX} {}", mail_id(&env)),
        _ => OUTER_SUBJECT_PREFIX.to_string(),
    }
}

/// Enthält der Text eine hamterm-Rüstung?
pub fn is_encrypted(text: &str) -> bool {
    text.to_ascii_uppercase().contains(BEGIN)
}

/// Binärer Umschlag zwischen den Markierungen. `None`, wenn der Text keine
/// Rüstung enthält. Leerzeichen, Zeilenumbrüche (auch CRLF) und
/// Kleinbuchstaben werden toleriert; nur dieser Teil wird ausgewertet.
pub fn find_envelope(text: &str) -> Option<Result<Vec<u8>, OpenError>> {
    let up = text.to_ascii_uppercase();
    let start = up.find(BEGIN)? + BEGIN.len();
    let Some(len) = up[start..].find(END) else {
        return Some(Err(OpenError::Malformed));
    };
    let clean: Vec<u8> = up.as_bytes()[start..start + len]
        .iter()
        .copied()
        .filter(|b| !b.is_ascii_whitespace() && *b != b'=')
        .collect();
    Some(
        BASE32_NOPAD
            .decode(&clean)
            .map_err(|_| OpenError::Malformed),
    )
}

/// Art und Kopf prüfen (Version, Länge).
pub fn target(env: &[u8]) -> Result<Target, OpenError> {
    match env {
        [VERSION, KIND_PERSON, ..] if env.len() >= HEAD_PERSON + AEAD_TAG => Ok(Target::Person),
        [VERSION, KIND_GROUP, ..] if env.len() >= HEAD_GROUP + AEAD_TAG => {
            let mut id = [0u8; 4];
            id.copy_from_slice(&env[2..6]);
            Ok(Target::Group(id))
        }
        [v, ..] if *v > VERSION => Err(OpenError::NewerVersion),
        _ => Err(OpenError::Malformed),
    }
}

fn person_decrypt(env: &[u8], key: &StationKey) -> Option<Vec<u8>> {
    let mut eph = [0u8; 32];
    eph.copy_from_slice(&env[2..HEAD_PERSON]);
    let dh = key.x25519_secret().diffie_hellman(&XPublic::from(eph));
    if !dh.was_contributory() {
        return None;
    }
    let k = person_key(&eph, &key.public(), dh.as_bytes());
    aead_open(&k, &[0u8; 12], &env[..HEAD_PERSON], &env[HEAD_PERSON..])
}

/// Mail an eine Person öffnen; versucht der Reihe nach alle `keys` (den
/// aktuellen und alle alten Stationsschlüssel).
pub fn open_person(env: &[u8], keys: &[StationKey]) -> Result<Opened, OpenError> {
    if target(env)? != Target::Person {
        return Err(OpenError::Malformed);
    }
    for key in keys {
        if let Some(pt) = person_decrypt(env, key) {
            let mut r = [0u8; 64];
            r[..32].copy_from_slice(&key.public());
            r[32..].copy_from_slice(&env[2..HEAD_PERSON]);
            return parse_inner(&pt, KIND_PERSON, &r, Target::Person);
        }
    }
    Err(OpenError::NotForThisKey)
}

fn group_decrypt(env: &[u8], group: &[u8; 32]) -> Option<Vec<u8>> {
    let mut nonce = [0u8; 12];
    nonce.copy_from_slice(&env[6..HEAD_GROUP]);
    aead_open(
        &group_mail_key(group),
        &nonce,
        &env[..HEAD_GROUP],
        &env[HEAD_GROUP..],
    )
}

/// Mail mit Gruppenschlüssel öffnen. Passt die Kennung nicht zum
/// Schlüssel: „Gruppenschlüssel fehlt“.
pub fn open_group(env: &[u8], group: &[u8; 32]) -> Result<Opened, OpenError> {
    let Target::Group(id) = target(env)? else {
        return Err(OpenError::Malformed);
    };
    if id != group_id(group) {
        return Err(OpenError::GroupKeyMissing);
    }
    let pt = group_decrypt(env, group).ok_or(OpenError::Malformed)?;
    parse_inner(&pt, KIND_GROUP, &env[2..HEAD_GROUP], Target::Group(id))
}

/// Klartext zerlegen, Signatur prüfen, entpacken.
fn parse_inner(pt: &[u8], kind: u8, r: &[u8], target: Target) -> Result<Opened, OpenError> {
    let bad = OpenError::Malformed;
    if pt.len() < INNER_FIXED + 4 + 1 {
        return Err(bad);
    }
    let mut id = [0u8; 32];
    id.copy_from_slice(&pt[..32]);
    let mut sig = [0u8; 64];
    sig.copy_from_slice(&pt[32..INNER_FIXED]);
    let tail = &pt[INNER_FIXED..];
    let timestamp = u32::from_be_bytes([tail[0], tail[1], tail[2], tail[3]]);
    let mut pos = 4;
    let mut field = |max: usize| -> Result<&[u8], OpenError> {
        let n = *tail.get(pos).ok_or(bad)? as usize;
        let f = tail.get(pos + 1..pos + 1 + n).ok_or(bad)?;
        if !(1..=max).contains(&n) {
            return Err(bad);
        }
        pos += 1 + n;
        Ok(f)
    };
    let call = String::from_utf8(field(6)?.to_vec()).map_err(|_| bad)?;
    let address = String::from_utf8(field(MAX_ADDRESS)?.to_vec()).map_err(|_| bad)?;
    if normalize_call(&call).ok().as_deref() != Some(call.as_str()) || !valid_address(&address) {
        return Err(bad);
    }
    let packed = &tail[pos..];
    // Erst die Signatur, dann entpacken.
    let ok = VerifyingKey::from_bytes(&id)
        .map(|vk| {
            vk.verify_strict(&signed_message(kind, r, tail), &Signature::from_bytes(&sig))
                .is_ok()
        })
        .unwrap_or(false);
    if !ok {
        return Err(OpenError::BadSignature);
    }
    let plain = unpack(packed)?;
    let zero = plain.iter().position(|&b| b == 0).ok_or(bad)?;
    let subject = std::str::from_utf8(&plain[..zero]).map_err(|_| bad)?;
    let text = std::str::from_utf8(&plain[zero + 1..]).map_err(|_| bad)?;
    Ok(Opened {
        kind: target,
        sender_id: id,
        sender_call: call,
        address,
        timestamp,
        subject: subject.to_string(),
        text: text.to_string(),
    })
}

fn unpack(packed: &[u8]) -> Result<Vec<u8>, OpenError> {
    let mut out = Vec::new();
    flate2::read::DeflateDecoder::new(packed)
        .take(MAX_UNPACKED as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|_| OpenError::Malformed)?;
    if out.len() > MAX_UNPACKED {
        return Err(OpenError::TooLarge);
    }
    Ok(out)
}

/// Rufzeichen aus der Kopfzeile (auch ältere Fassungen); nur Hinweis.
pub fn header_call(text: &str) -> Option<String> {
    let head = &text[..text.to_ascii_uppercase().find(BEGIN).unwrap_or(text.len())];
    [HEADER_PREFIX, OLD_HEADER_EN_PREFIX, OLD_HEADER_DE_PREFIX]
        .iter()
        .find_map(|p| {
            let rest = &head[head.find(p)? + p.len()..];
            let call = rest.split([',', '\r', '\n']).next()?;
            normalize_call(call).ok()
        })
}

/// Status des Absenders: Schlüssel bekannt → dessen Status („ersetzt“ gilt
/// als strittig); Rufzeichen bekannt, Schlüssel nicht → strittig;
/// Rufzeichen unbekannt → unbekannt. `keys` = alle Schlüssel des
/// signierten Rufzeichens aus dem Vertrauensspeicher.
pub fn sender_trust(keys: &[PeerKey], id: &[u8; 32]) -> SenderTrust {
    if keys.is_empty() {
        return SenderTrust::Unknown;
    }
    match keys.iter().find(|k| &k.pubkey == id).map(|k| k.status) {
        Some(TrustStatus::Confirmed) => SenderTrust::Confirmed,
        Some(TrustStatus::Unconfirmed) => SenderTrust::Unconfirmed,
        _ => SenderTrust::Disputed,
    }
}

/// Adressteil: `Name <oe2wao-8@oe2xzr>` → `OE2WAO`.
fn address_part(s: &str) -> String {
    let s = s.trim();
    let s = match (s.find('<'), s.rfind('>')) {
        (Some(a), Some(b)) if a < b => &s[a + 1..b],
        _ => s,
    };
    norm_address(s.split('@').next().unwrap_or(""))
}

/// Hinweise: Absender der Box (From), Kopfzeile bzw. tatsächliche
/// Empfänger-Adresse (Rufzeichen bzw. Rubrik) weichen von den signierten
/// Angaben ab. Leere Angaben ergeben keinen Hinweis.
pub fn hints(o: &Opened, box_from: &str, header: Option<&str>, actual_address: &str) -> Vec<Hint> {
    let mut v = Vec::new();
    let from = address_part(box_from);
    if !from.is_empty() && from != o.sender_call {
        v.push(Hint::FromMismatch { from });
    }
    if let Some(h) = header.filter(|h| *h != o.sender_call) {
        v.push(Hint::HeaderMismatch { header: h.into() });
    }
    let actual = address_part(actual_address);
    if !actual.is_empty() && actual != o.address {
        v.push(Hint::AddressMismatch { actual });
    }
    v
}

/// Schlüssel für eine Mail an eine Person. Genau ein Empfänger je Mail
/// (das Format kennt nur einen): von den nicht ersetzten Schlüsseln der
/// zuletzt gesehene; ist einer davon strittig, gar keiner, bis der Nutzer
/// entschieden hat.
pub fn choose_recipient_key(keys: &[PeerKey]) -> Result<&PeerKey, KeyChoiceError> {
    let live: Vec<&PeerKey> = keys
        .iter()
        .filter(|k| k.status != TrustStatus::Replaced)
        .collect();
    if live.iter().any(|k| k.status == TrustStatus::Disputed) {
        return Err(KeyChoiceError::Disputed);
    }
    // Bei Gleichstand der spätere Eintrag (jüngerer Schlüssel).
    live.into_iter()
        .max_by_key(|k| k.last_seen_ms)
        .ok_or(KeyChoiceError::NoKey)
}

// ---------------------------------------------------------------------------
// Nur für Tests: Angreifer-Umschläge.

#[cfg(test)]
fn test_letter() -> Letter<'static> {
    Letter {
        sender_call: "OE2WAO",
        address: "OE1XYZ",
        timestamp: 1,
        subject: "S",
        text: "T",
    }
}

/// Umschlag mit fremder Absender-id, signiert mit dem eigenen Schlüssel.
#[cfg(test)]
pub(super) fn forge_person(
    mallory: &StationKey,
    claimed_id: &[u8; 32],
    recipient_id: &[u8; 32],
) -> Vec<u8> {
    let l = test_letter();
    let tail = build_tail(&l, &pack(&l).unwrap()).unwrap();
    person_envelope(recipient_id, StaticSecret::random_from_rng(OsRng), |r| {
        let sig = mallory.sign(&signed_message(KIND_PERSON, r, &tail));
        [claimed_id.as_slice(), &sig, &tail].concat()
    })
    .unwrap()
}

/// Öffnet den Umschlag und verschlüsselt den Klartext unverändert an `third`.
#[cfg(test)]
pub(super) fn reencrypt_person(env: &[u8], key: &StationKey, third: &[u8; 32]) -> Vec<u8> {
    let pt = person_decrypt(env, key).unwrap();
    person_envelope(third, StaticSecret::random_from_rng(OsRng), |_| pt).unwrap()
}

/// Öffnet den Gruppen-Umschlag und verpackt ihn mit anderer Nonce.
#[cfg(test)]
pub(super) fn regroup_with_nonce(env: &[u8], group: &[u8; 32], nonce: [u8; 12]) -> Vec<u8> {
    let pt = group_decrypt(env, group).unwrap();
    group_envelope(group, nonce, |_| pt).unwrap()
}

/// Gültig signierter Umschlag, der auf `n` Byte entpackt.
#[cfg(test)]
pub(super) fn bomb_person(sender: &StationKey, recipient_id: &[u8; 32], n: usize) -> Vec<u8> {
    let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
    enc.write_all(&vec![b'x'; n]).unwrap();
    let packed = enc.finish().unwrap();
    seal_person_with(
        sender,
        &test_letter(),
        recipient_id,
        StaticSecret::random_from_rng(OsRng),
        &packed,
    )
    .unwrap()
}
