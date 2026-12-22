//! Tests für `secure.rs`: Verfassen/Lesen verschlüsselter Mail mit
//! Stationsverzeichnis (Vertrauensspeicher, Gruppenschlüssel) und Tresor.

use std::path::Path;

use super::crypt::{Hint, OpenError, SenderTrust};
use super::secure::*;
use crate::groupkey::GroupKey;
use crate::hmode::sec::fingerprint_text;
use crate::keys;
use crate::settings::Settings;
use crate::store::keys::TrustStatus;
use crate::store::mail::{MailFolder, NewMail};
use crate::store::Store;
use crate::vault::{KeyProtector, UnprotectError, Vault};
use zeroize::Zeroizing;

struct XorProtector;
impl KeyProtector for XorProtector {
    fn protect(&self, key: &[u8]) -> Result<Vec<u8>, String> {
        Ok(key.iter().map(|b| b ^ 0x5A).collect())
    }
    fn unprotect(&self, blob: &[u8]) -> Result<Zeroizing<Vec<u8>>, UnprotectError> {
        Ok(Zeroizing::new(blob.iter().map(|b| b ^ 0x5A).collect()))
    }
}

fn vault(dir: &Path) -> Vault {
    Vault::new(dir.to_path_buf(), Box::new(XorProtector))
}

fn settings(call: &str, emergency: bool) -> Settings {
    let mut s = Settings::default();
    s.set_single_call(call, 0);
    s.advanced.emergency.enabled = emergency;
    s.advanced.emergency.legal_ack_at = emergency.then_some(1_700_000_000);
    s
}

const NOW: u32 = 1_764_288_000;

/// Station mit Tresor und eigenem Stationsverzeichnis.
struct Station {
    _dir: tempfile::TempDir,
    vault: Vault,
    store: Store,
    settings: Settings,
}

fn station(call: &str) -> Station {
    let dir = tempfile::tempdir().unwrap();
    let mut vault = vault(dir.path());
    keys::ensure_station_key(&mut vault, call).unwrap();
    Station {
        _dir: dir,
        vault,
        store: Store::open_memory().unwrap(),
        settings: settings(call, true),
    }
}

fn public(s: &mut Station) -> [u8; 32] {
    let call = s.settings.default_call().unwrap_or("").to_string();
    keys::station_key(&mut s.vault, &call)
        .unwrap()
        .unwrap()
        .public()
}

/// Empfangene Mail mit `body` im Posteingang bzw. in der Rubrik.
fn receive(
    st: &Station,
    from: &str,
    to: &str,
    board: &str,
    body: &str,
) -> crate::store::mail::MailMessage {
    let id = st
        .store
        .mail_of("OE2WAO")
        .insert(&NewMail {
            folder: if board.is_empty() {
                MailFolder::Inbox
            } else {
                MailFolder::Board
            },
            board: board.into(),
            remote_id: format!("r{}", body.len()),
            article_no: None,
            radio_no: None,
            from_addr: from.into(),
            to_addr: to.into(),
            subject: crate::mail::crypt::outer_subject(body),
            date_ms: Some(1),
            size: body.len() as i64,
            lines: 1,
            body: Some(body.into()),
            raw_headers: String::new(),
            unread: true,
            raw: None,
        })
        .unwrap()
        .unwrap();
    st.store.mail_get(id).unwrap().unwrap()
}

#[test]
fn backend_refuses_without_emergency() {
    let mut a = station("OE2WAO");
    let pk_b = public(&mut station("OE1XYZ"));
    a.store.key_seen("OE1XYZ", &pk_b, 1, None).unwrap();
    a.settings = settings("OE2WAO", false);
    assert_eq!(
        person_target(&a.settings, &a.store, "OE1XYZ @ OE1XAB").unwrap_err(),
        Blocked::EmergencyOff
    );
    let e = seal_outgoing(
        &a.settings,
        "OE2WAO",
        &a.store,
        &mut a.vault,
        "OE1XYZ @ OE1XAB",
        "S",
        "T",
        None,
        NOW,
    )
    .unwrap_err();
    assert_eq!(e, MSG_EMERGENCY_OFF);
    // Rechtshinweis fehlt: ebenfalls aus.
    a.settings.advanced.emergency.enabled = true;
    assert_eq!(
        person_target(&a.settings, &a.store, "OE1XYZ").unwrap_err(),
        Blocked::EmergencyOff
    );
    assert!(seal_outgoing(
        &a.settings,
        "OE2WAO",
        &a.store,
        &mut a.vault,
        "OE1XYZ",
        "S",
        "T",
        None,
        NOW
    )
    .is_err());
}

#[test]
fn person_compose_rules() {
    let a = station("OE2WAO");
    let s = &a.settings;
    // Kein Rufzeichen (Rubrik) → nur mit Gruppenschlüssel.
    assert_eq!(
        person_target(s, &a.store, "ALLE @ OE").unwrap_err(),
        Blocked::NotACall
    );
    // Unbekannt.
    assert_eq!(
        person_target(s, &a.store, "OE1XYZ @ OE1XAB").unwrap_err(),
        Blocked::NoKey
    );
    // Bekannt, unbestätigt: erlaubt, Status und Fingerabdruck sichtbar.
    let k1 = [7u8; 32];
    let k1 = crate::hmode::sec::StationKey::from_bytes(&k1).public();
    a.store.key_seen("OE1XYZ", &k1, 5, None).unwrap();
    let t = person_target(s, &a.store, "oe1xyz-3 @ oe1xab").unwrap();
    assert_eq!(
        (t.call.as_str(), t.status, t.fingerprint.clone()),
        ("OE1XYZ", TrustStatus::Unconfirmed, fingerprint_text(&k1))
    );
    // Zweiter Schlüssel ohne Nachweis → strittig → gesperrt.
    let k2 = crate::hmode::sec::StationKey::from_bytes(&[8u8; 32]).public();
    a.store.key_seen("OE1XYZ", &k2, 6, None).unwrap();
    assert_eq!(
        person_target(s, &a.store, "OE1XYZ").unwrap_err(),
        Blocked::Disputed
    );
}

/// Absender und Signatur kommen vom übergebenen Rufzeichen, nicht vom
/// Standard-Rufzeichen.
#[test]
fn seal_uses_given_call() {
    let mut a = station("OE2WAO");
    keys::ensure_station_key(&mut a.vault, "OE2XKL").unwrap();
    let mut b = station("OE1XYZ");
    let pk_b = public(&mut b);
    a.store.key_seen("OE1XYZ", &pk_b, 1, None).unwrap();
    let env = seal_outgoing(
        &a.settings,
        "oe2xkl-3",
        &a.store,
        &mut a.vault,
        "OE1XYZ @ OE1XAB",
        "Lage",
        "Text",
        None,
        NOW,
    )
    .unwrap();
    assert!(
        env.starts_with("Secure hamterm message from OE2XKL"),
        "{env}"
    );
    let m = receive(&b, "oe2xkl@oe2xzr", "oe1xyz@oe1xab", "", &env);
    let d = decrypt_mail(&b.store, &mut b.vault, "OE1XYZ", &m).unwrap();
    assert_eq!(d.sender_call, "OE2XKL");
    let pk_xkl = keys::station_key(&mut a.vault, "OE2XKL")
        .unwrap()
        .unwrap()
        .public();
    assert_eq!(d.sender_fingerprint, fingerprint_text(&pk_xkl));
}

#[test]
fn person_end_to_end_never_writes_trust_store() {
    let mut a = station("OE2WAO");
    let mut b = station("OE1XYZ");
    let pk_a = public(&mut a);
    let pk_b = public(&mut b);
    a.store.key_seen("OE1XYZ", &pk_b, 1, None).unwrap();
    let env = seal_outgoing(
        &a.settings,
        "OE2WAO",
        &a.store,
        &mut a.vault,
        "OE1XYZ @ OE1XAB",
        "Lage",
        "Strom aus",
        None,
        NOW,
    )
    .unwrap();
    assert!(env.starts_with("Secure hamterm message from OE2WAO"));
    let m = receive(&b, "oe2wao@oe2xzr.aut.eu", "oe1xyz@oe1xab", "", &env);
    assert!(m.encrypted);
    let call = b.settings.default_call().unwrap_or("").to_string();
    let d = decrypt_mail(&b.store, &mut b.vault, &call, &m).unwrap();
    assert_eq!((d.subject.as_str(), d.text.as_str()), ("Lage", "Strom aus"));
    assert_eq!(d.sender_call, "OE2WAO");
    assert_eq!(d.sender_fingerprint, fingerprint_text(&pk_a));
    assert_eq!(d.trust, SenderTrust::Unknown);
    assert_eq!(d.timestamp_ms, NOW as i64 * 1000);
    assert_eq!(d.kind, "person");
    assert!(d.hints.is_empty(), "{:?}", d.hints);
    // Mail trägt nie etwas in den Vertrauensspeicher ein.
    assert!(b.store.key_lookup("OE2WAO").unwrap().is_empty());
    // Nach einem Funkkontakt: Status aus dem Speicher.
    b.store.key_seen("OE2WAO", &pk_a, 2, None).unwrap();
    assert_eq!(
        decrypt_mail(&b.store, &mut b.vault, &call, &m)
            .unwrap()
            .trust,
        SenderTrust::Unconfirmed
    );
    b.store
        .key_set_status("OE2WAO", &pk_a, TrustStatus::Confirmed)
        .unwrap();
    assert_eq!(
        decrypt_mail(&b.store, &mut b.vault, &call, &m)
            .unwrap()
            .trust,
        SenderTrust::Confirmed
    );
    // Rohfassung bleibt gespeichert (erneut entschlüsselbar).
    assert_eq!(
        b.store.mail_get(m.id).unwrap().unwrap().body.as_deref(),
        Some(env.as_str())
    );
}

#[test]
fn disputed_sender_and_hints() {
    let mut a = station("OE2WAO");
    let mut b = station("OE1XYZ");
    let pk_b = public(&mut b);
    a.store.key_seen("OE1XYZ", &pk_b, 1, None).unwrap();
    let env = seal_outgoing(
        &a.settings,
        "OE2WAO",
        &a.store,
        &mut a.vault,
        "OE1XYZ",
        "S",
        "T",
        None,
        NOW,
    )
    .unwrap();
    // B kennt OE2WAO mit einem anderen Schlüssel (z. B. zweiter Rechner):
    // strittig. Box-Absender und Empfänger weichen ab: Hinweise.
    let other = crate::hmode::sec::StationKey::from_bytes(&[9u8; 32]).public();
    b.store.key_seen("OE2WAO", &other, 1, None).unwrap();
    let m = receive(&b, "oe9bad@oe2xzr", "oe1abc@oe1xab", "", &env);
    let call = b.settings.default_call().unwrap_or("").to_string();
    let d = decrypt_mail(&b.store, &mut b.vault, &call, &m).unwrap();
    assert_eq!(d.trust, SenderTrust::Disputed);
    assert_eq!(
        d.hints,
        vec![
            Hint::FromMismatch {
                from: "OE9BAD".into()
            },
            Hint::AddressMismatch {
                actual: "OE1ABC".into()
            }
        ]
    );
}

#[test]
fn old_station_key_still_decrypts_and_wrong_key_is_clear() {
    let mut a = station("OE2WAO");
    let mut b = station("OE1XYZ");
    let pk_b = public(&mut b);
    a.store.key_seen("OE1XYZ", &pk_b, 1, None).unwrap();
    let env = seal_outgoing(
        &a.settings,
        "OE2WAO",
        &a.store,
        &mut a.vault,
        "OE1XYZ",
        "S",
        "alt",
        None,
        NOW,
    )
    .unwrap();
    keys::rotate(&mut b.vault, "OE1XYZ").unwrap();
    let m = receive(&b, "oe2wao@x", "oe1xyz@x", "", &env);
    let call = b.settings.default_call().unwrap_or("").to_string();
    assert_eq!(
        decrypt_mail(&b.store, &mut b.vault, &call, &m)
            .unwrap()
            .text,
        "alt"
    );
    // Dritte Station: nicht für diesen Schlüssel.
    let mut c = station("OE3CCC");
    let m = receive(&c, "oe2wao@x", "oe3ccc@x", "", &env);
    assert_eq!(
        decrypt_mail(&c.store, &mut c.vault, "OE3CCC", &m).unwrap_err(),
        OpenError::NotForThisKey
    );
    // Kein verschlüsselter Text.
    let m = receive(&c, "oe2wao@x", "oe3ccc@x", "", "Hallo");
    assert_eq!(
        decrypt_mail(&c.store, &mut c.vault, "OE3CCC", &m).unwrap_err(),
        OpenError::Malformed
    );
}

#[test]
fn group_end_to_end_and_missing_key() {
    let mut a = station("OE2WAO");
    let mut b = station("OE1XYZ");
    let g = GroupKey::generate("Notfunk").unwrap();
    let id = a.store.group_key_add(&mut a.vault, &g, 1).unwrap();
    let env = seal_outgoing(
        &a.settings,
        "OE2WAO",
        &a.store,
        &mut a.vault,
        "NOTFUNK @ OE",
        "Lage",
        "Gruppe",
        Some(id),
        NOW,
    )
    .unwrap();
    // Ohne Gruppenschlüssel: klare Meldung.
    let m = receive(&b, "oe2wao@oe2xzr", "notfunk@oe", "ampr.bbs.notfunk", &env);
    let call = b.settings.default_call().unwrap_or("").to_string();
    assert_eq!(
        decrypt_mail(&b.store, &mut b.vault, &call, &m).unwrap_err(),
        OpenError::GroupKeyMissing
    );
    let g2 = GroupKey {
        name: g.name.clone(),
        key: g.key.clone(),
    };
    b.store.group_key_add(&mut b.vault, &g2, 1).unwrap();
    let d = decrypt_mail(&b.store, &mut b.vault, &call, &m).unwrap();
    assert_eq!((d.kind, d.text.as_str()), ("group", "Gruppe"));
    assert_eq!(d.group_name.as_deref(), Some("Notfunk"));
    assert!(d.hints.is_empty(), "{:?}", d.hints);
    // Unbekannte Gruppe beim Senden.
    assert!(seal_outgoing(
        &a.settings,
        "OE2WAO",
        &a.store,
        &mut a.vault,
        "ALLE @ OE",
        "x",
        "y",
        Some([1, 2, 3, 4]),
        NOW
    )
    .is_err());
    // An Person ohne Schlüssel: abgelehnt mit Grund.
    let e = seal_outgoing(
        &a.settings,
        "OE2WAO",
        &a.store,
        &mut a.vault,
        "OE5NEW",
        "x",
        "y",
        None,
        NOW,
    )
    .unwrap_err();
    assert_eq!(e, Blocked::NoKey.to_string());
}
