//! Verschlüsselte Mail mit Stationsverzeichnis und Tresor (9.11): Schlüssel
//! wählen, versiegeln, öffnen. Das Format selbst liegt in [`super::crypt`].
//!
//! Regeln: Verschlüsseln nur mit eingeschalteten Notfallfunktionen (auch
//! hier geprüft, nicht nur in der Oberfläche); an eine Person nur mit einem
//! bekannten, nicht strittigen Schlüssel; an eine Rubrik nur mit einem
//! gewählten Gruppenschlüssel; genau ein Empfänger je Mail. Lesen schreibt
//! nie in den Vertrauensspeicher.

use serde::Serialize;

use super::crypt::{
    choose_recipient_key, find_envelope, header_call, hints, open_group, open_person, seal_group,
    seal_person, sender_trust, Hint, KeyChoiceError, Letter, OpenError, SenderTrust, Target,
};
use crate::hmode::sec::{fingerprint_text, normalize_call, StationKey};
use crate::keys;
use crate::settings::Settings;
use crate::store::keys::TrustStatus;
use crate::store::mail::{MailFolder, MailMessage};
use crate::store::Store;
use crate::vault::Vault;

pub const MSG_EMERGENCY_OFF: &str = "Notfallfunktionen sind aus – keine Verschlüsselung möglich";
pub const MSG_GROUP_UNKNOWN: &str = "Gruppenschlüssel nicht gefunden";

/// Warum der Schalter „verschlüsseln“ an eine Person gesperrt ist.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Blocked {
    EmergencyOff,
    /// Empfänger ist kein Rufzeichen (Rubrik): nur mit Gruppenschlüssel.
    NotACall,
    /// Kein Schlüssel des Rufzeichens bekannt (erst ein Funkkontakt im
    /// hamterm-Modus speichert ihn).
    NoKey,
    /// Schlüssel strittig: erst in den Kontakten entscheiden.
    Disputed,
}

impl std::fmt::Display for Blocked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Blocked::EmergencyOff => MSG_EMERGENCY_OFF,
            Blocked::NotACall => {
                "Empfänger ist kein Rufzeichen – an Rubriken nur mit Gruppenschlüssel"
            }
            Blocked::NoKey => "Kein Schlüssel dieser Station bekannt",
            Blocked::Disputed => {
                "Schlüssel dieser Station strittig – erst in den Kontakten entscheiden"
            }
        })
    }
}

/// Gewählter Schlüssel einer Person (für Anzeige und Versiegeln).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PersonTarget {
    pub call: String,
    pub fingerprint: String,
    pub status: TrustStatus,
    #[serde(skip)]
    pub pubkey: [u8; 32],
}

/// Notfallfunktionen an (nur mit bestätigtem Rechtshinweis).
pub fn emergency_on(settings: &Settings) -> bool {
    settings.emergency_on()
}

/// Adressteil vor `@`, ohne Leerzeichen.
fn address_of(to: &str) -> &str {
    to.split('@').next().unwrap_or("").trim()
}

/// Rufzeichen (Format 9.1, mit Buchstabe und Ziffer wie in der Oberfläche);
/// sonst Rubrik (`ALLE`, `NOTFUNK`).
fn person_call(addr: &str) -> Option<String> {
    let call = normalize_call(addr).ok()?;
    let b = call.as_bytes();
    (b.iter().any(u8::is_ascii_digit) && b.iter().any(u8::is_ascii_alphabetic)).then_some(call)
}

/// Empfänger ist eine Person (Rufzeichen vor `@`), keine Rubrik.
pub fn is_person_address(to: &str) -> bool {
    person_call(address_of(to)).is_some()
}

/// Schlüssel für eine Mail an die Person `to` (`CALL` oder `CALL @ BOX`).
/// Fehler des Vertrauensspeichers gelten vorsichtig als „strittig“.
pub fn person_target(
    settings: &Settings,
    store: &Store,
    to: &str,
) -> Result<PersonTarget, Blocked> {
    if !emergency_on(settings) {
        return Err(Blocked::EmergencyOff);
    }
    let call = person_call(address_of(to)).ok_or(Blocked::NotACall)?;
    let keys = store.key_lookup(&call).map_err(|_| Blocked::Disputed)?;
    let k = choose_recipient_key(&keys).map_err(|e| match e {
        KeyChoiceError::NoKey => Blocked::NoKey,
        KeyChoiceError::Disputed => Blocked::Disputed,
    })?;
    Ok(PersonTarget {
        call,
        fingerprint: fingerprint_text(&k.pubkey),
        status: k.status,
        pubkey: k.pubkey,
    })
}

/// Fertige Mail (Kopfzeilen und Rüstung) an `to`: mit `group` an die Rubrik
/// bzw. Adresse unter dem Gruppenschlüssel, sonst an die Person. Absender und
/// Signatur sind die des eigenen Rufzeichens `own_call` (SSID egal). Jeder
/// Aufruf verschlüsselt neu (neuer flüchtiger Schlüssel bzw. neue Nonce).
#[allow(clippy::too_many_arguments)]
pub fn seal_outgoing(
    settings: &Settings,
    own_call: &str,
    store: &Store,
    vault: &mut Vault,
    to: &str,
    subject: &str,
    text: &str,
    group: Option<[u8; 4]>,
    now_s: u32,
) -> Result<String, String> {
    if !emergency_on(settings) {
        return Err(MSG_EMERGENCY_OFF.into());
    }
    let mail_call = crate::own_calls::base_call(own_call);
    if mail_call.is_empty() {
        return Err("Kein eigenes Rufzeichen für Mail".into());
    }
    let own = keys::ensure_station_key(vault, &mail_call)?;
    let letter = Letter {
        sender_call: &mail_call,
        address: address_of(to),
        timestamp: now_s,
        subject,
        text,
    };
    match group {
        Some(id) => {
            let g = store
                .group_key_get(vault, &id)?
                .ok_or_else(|| MSG_GROUP_UNKNOWN.to_string())?;
            seal_group(&own, &letter, &g.key)
        }
        None => {
            let t = person_target(settings, store, to).map_err(|b| b.to_string())?;
            seal_person(&own, &letter, &t.pubkey)
        }
    }
}

/// Geöffnete Mail für den Leser.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Decrypted {
    /// `person` oder `group`.
    pub kind: &'static str,
    pub group_id: Option<String>,
    pub group_name: Option<String>,
    pub subject: String,
    pub text: String,
    /// Signiertes Rufzeichen des Absenders.
    pub sender_call: String,
    pub sender_fingerprint: String,
    pub trust: SenderTrust,
    /// Signierte Empfänger-Adresse.
    pub address: String,
    /// Signierter Zeitpunkt (ms).
    pub timestamp_ms: i64,
    pub hints: Vec<Hint>,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Eigener und alle alten Stationsschlüssel.
fn own_keys(vault: &mut Vault, call: &str) -> Result<Vec<StationKey>, OpenError> {
    let mut v: Vec<StationKey> = keys::station_key(vault, call)
        .map_err(|_| OpenError::KeyUnavailable)?
        .into_iter()
        .collect();
    v.extend(keys::old_keys(vault, call).map_err(|_| OpenError::KeyUnavailable)?);
    if v.is_empty() {
        return Err(OpenError::NotForThisKey);
    }
    Ok(v)
}

/// Öffnet die gespeicherte Rohfassung einer empfangenen Mail (jedes Mal neu;
/// der Klartext wird nicht gespeichert). Liest den Vertrauensspeicher nur.
pub fn decrypt_mail(
    store: &Store,
    vault: &mut Vault,
    own_call: &str,
    m: &MailMessage,
) -> Result<Decrypted, OpenError> {
    let body = m.body.as_deref().unwrap_or("");
    let env = find_envelope(body).ok_or(OpenError::Malformed)??;
    let (o, group_name) = match super::crypt::target(&env)? {
        Target::Person => (open_person(&env, &own_keys(vault, own_call)?)?, None),
        Target::Group(id) => {
            // Nicht vorhanden oder auf diesem Rechner nicht lesbar: fehlt.
            let g = store
                .group_key_get(vault, &id)
                .ok()
                .flatten()
                .ok_or(OpenError::GroupKeyMissing)?;
            (open_group(&env, &g.key)?, Some(g.name.clone()))
        }
    };
    let trust = match store.key_lookup(&o.sender_call) {
        Ok(keys) => sender_trust(&keys, &o.sender_id),
        Err(_) => SenderTrust::Disputed,
    };
    // Rubrik: Kurzname aus dem NNTP-Gruppennamen (`ampr.bbs.notfunk` → `notfunk`).
    let actual = if m.folder == MailFolder::Board {
        m.board.rsplit('.').next().unwrap_or("")
    } else {
        m.to_addr.as_str()
    };
    let hints = hints(&o, &m.from_addr, header_call(body).as_deref(), actual);
    Ok(Decrypted {
        kind: match o.kind {
            Target::Person => "person",
            Target::Group(_) => "group",
        },
        group_id: match o.kind {
            Target::Group(id) => Some(hex(&id)),
            Target::Person => None,
        },
        group_name,
        sender_fingerprint: fingerprint_text(&o.sender_id),
        sender_call: o.sender_call,
        trust,
        address: o.address,
        timestamp_ms: o.timestamp as i64 * 1000,
        subject: o.subject,
        text: o.text,
        hints,
    })
}
