//! Tests für `crypt.rs` (Abschnitt 9.11). Referenzwerte „Python“ stammen aus
//! einer unabhängigen Umsetzung mit dem Python-Paket `cryptography`
//! (OpenSSL) und `zlib`; die Umrechnung Ed25519 → X25519 dort von Hand
//! (`u = (1 + y) / (1 − y)`, geheimer Teil = SHA-512(Seed)[0..32]).

use super::crypt::*;
use crate::hmode::sec::{group_id, StationKey};
use crate::store::keys::{PeerKey, TrustStatus};
use x25519_dalek::StaticSecret;

fn seq(s: u8) -> [u8; 32] {
    std::array::from_fn(|i| s.wrapping_add(i as u8))
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

const TS: u32 = 1_764_288_000;
const SUBJECT: &str = "Lagebericht";
const TEXT: &str = "Strom aus in Salzburg-Nord.\nBitte melden. Grüße";
const REF_PACKED: &str = "f3494c4f4d4a2dca4cce2861082e29cacf55482c2d56c8cc53084ecca94a2a2d4ad7f5cb2f4ad1e372ca2c294955c84dcd4949cdd353702f3abce7f0fc5400";
const REF_PERSON: &str = "010164b101b1d0be5a8704bd078f9895001fc03e8e9f9522f188dd128d9846d48466fd4ce165289b98e144a92da82ebd65ccf8cdde446604a4e54ba3af05e813ea04b9a682e31d86824402465100734e888501c0d95f743ab43012390971327912adbb17fb4799d569b4ed82ba0226a0ef58f7bed94c231ff707e640008b546ec38f0a8859da28ce4148b75f3f8abcfbac41040030ecf092cdb297f5b0709c2807f8d0893f1bc9f75bef51f407aebac4147d431357d524333933b0f002b814049d0c7d8b50eacd27c9c070cde3b912fb649094d219d2cb0b022532c9f72d741fb316fc";
const REF_GROUP: &str = "0102091829fca0a1a2a3a4a5a6a7a8a9aaabced457a5e48c87245676a6dc2b5fb1eaf91c14cafd029db7730d88bf76d40672feef7f3f6f418459162b72a7b3a96a5fa6873731a9a99926cbd6b45172df37f220ddea6d6c696fa36b935ad48f7b0cb9a136af9041e4312bd61386ad53b6d73e7581bd0333039492833b1cb52434024735735591203b9639ac1f3243bce2ba28dfd746075a8b7bfee598529a4776e6a72d5e87226b1d6d2f8cc96899b05b51a9a9e325751ae430e59e0e8067d4fda198e0006d38de18beb299ccf13bec7928ae55c9";
/// Python-Rüstung von `REF_PERSON` (base32, 64 Zeichen je Zeile).
const REF_ARMOUR: &str = "AEAWJMIBWHIL4WUHAS6QPD4YSUAB7QB6R2PZKIXRRDORFDMYI3KIIZX5JTQWKKE3
TDQUJKJNVAXL2ZOM7DG54RDGASSOKS5DV4C6QE7KAS42NAXDDWDIERACIZIQA42O
RCCQDQGZL52DVNBQCI4QS4JSPEJK3OYX7NDZTVLJWTWYFOQCE2QO6WHXX3MUYIY7
64D6MQAARNKG5Q4PBKEFTWRIZZAURN27H6FLZ65MIECAAMHM6CJM3MUX6WYHBHBI
A74NBCJ7DPE7OW7PKH2APLV2YQKH2QYTK7KSIMZZGOYPAAVYCQCJ2DD5RNIOVTJH
ZHAHBTPDXEJPWZEQSTJBTUWLBMBCKMWJ64WXIH5TC36A";

fn sender() -> StationKey {
    StationKey::from_bytes(&seq(0x01))
}
fn recipient() -> StationKey {
    StationKey::from_bytes(&seq(0x21))
}

fn letter<'a>(address: &'a str, subject: &'a str, text: &'a str) -> Letter<'a> {
    Letter {
        sender_call: "OE2WAO",
        address,
        timestamp: TS,
        subject,
        text,
    }
}

fn person_mail(text: &str) -> String {
    seal_person(
        &sender(),
        &letter("OE1XYZ", SUBJECT, text),
        &recipient().public(),
    )
    .unwrap()
}

fn group_mail() -> String {
    seal_group(&sender(), &letter("NOTFUNK", SUBJECT, TEXT), &seq(0x81)).unwrap()
}

fn open_person_text(mail: &str, keys: &[StationKey]) -> Result<Opened, OpenError> {
    let env = find_envelope(mail).expect("Rüstung")?;
    assert_eq!(target(&env)?, Target::Person);
    open_person(&env, keys)
}

// --- Referenzwerte -------------------------------------------------------

#[test]
fn reference_person_bytes() {
    let env = seal_person_with(
        &sender(),
        &letter("OE1XYZ", SUBJECT, TEXT),
        &recipient().public(),
        StaticSecret::from(seq(0x41)),
        &hex(REF_PACKED),
    )
    .unwrap();
    assert_eq!(env, hex(REF_PERSON));
}

#[test]
fn reference_group_bytes() {
    let nonce: [u8; 12] = std::array::from_fn(|i| 0xA0 + i as u8);
    let env = seal_group_with(
        &sender(),
        &letter("NOTFUNK", SUBJECT, TEXT),
        &seq(0x81),
        nonce,
        &hex(REF_PACKED),
    )
    .unwrap();
    assert_eq!(env, hex(REF_GROUP));
}

#[test]
fn reference_mail_from_python_opens() {
    // Kopfzeile einer älteren Version: wird weiter gelesen.
    let mail = format!(
        "Verschlüsselte hamterm-Nachricht von OE2WAO, lesbar mit hamterm\n\n{BEGIN}\n{REF_ARMOUR}\n{END}\n"
    );
    let o = open_person_text(&mail, &[recipient()]).unwrap();
    assert_eq!((o.subject.as_str(), o.text.as_str()), (SUBJECT, TEXT));
    assert_eq!(o.sender_call, "OE2WAO");
    assert_eq!(o.sender_id, sender().public());
    assert_eq!(o.address, "OE1XYZ");
    assert_eq!(o.timestamp, TS);
    let g = hex(REF_GROUP);
    assert_eq!(target(&g).unwrap(), Target::Group(group_id(&seq(0x81))));
    let o = open_group(&g, &seq(0x81)).unwrap();
    assert_eq!((o.address.as_str(), o.text.as_str()), ("NOTFUNK", TEXT));
}

// --- Brief-Tests ---------------------------------------------------------

#[test]
fn person_roundtrip() {
    let mail = person_mail(TEXT);
    let o = open_person_text(&mail, &[recipient()]).unwrap();
    assert_eq!(o.subject, SUBJECT);
    assert_eq!(o.text, TEXT);
    assert_eq!(o.sender_call, "OE2WAO");
    assert_eq!(o.sender_id, sender().public());
    assert_eq!(o.address, "OE1XYZ");
    assert_eq!(o.timestamp, TS);
    assert_eq!(o.kind, Target::Person);
    assert_eq!(header_call(&mail).as_deref(), Some("OE2WAO"));
}

#[test]
fn group_roundtrip() {
    let mail = group_mail();
    let env = find_envelope(&mail).unwrap().unwrap();
    let id = group_id(&seq(0x81));
    assert_eq!(target(&env).unwrap(), Target::Group(id));
    let o = open_group(&env, &seq(0x81)).unwrap();
    assert_eq!((o.subject.as_str(), o.text.as_str()), (SUBJECT, TEXT));
    assert_eq!(o.address, "NOTFUNK");
    assert_eq!(o.kind, Target::Group(id));
}

#[test]
fn fresh_ephemeral_and_nonce_per_message() {
    // Jede Nachricht (und jeder erneute Versand über `seal_*`) mit neuem
    // eph bzw. neuer Nonce: gleiche Eingaben, verschiedene Umschläge.
    let a = find_envelope(&person_mail(TEXT)).unwrap().unwrap();
    let b = find_envelope(&person_mail(TEXT)).unwrap().unwrap();
    assert_ne!(a[2..34], b[2..34], "eph");
    let a = find_envelope(&group_mail()).unwrap().unwrap();
    let b = find_envelope(&group_mail()).unwrap().unwrap();
    assert_ne!(a[6..18], b[6..18], "Nonce");
}

#[test]
fn seven_bit_only() {
    for mail in [person_mail(TEXT), group_mail()] {
        let lines: Vec<&str> = mail.lines().collect();
        // Kopfzeile ohne „verschlüsselt“/„encrypted“ (nichts verrät die Art).
        assert_eq!(
            lines[0],
            "Secure hamterm message from OE2WAO, readable with hamterm"
        );
        assert_eq!(lines[1], "");
        assert_eq!(lines[2], BEGIN);
        let low = mail.to_lowercase();
        assert!(
            !low.contains("verschl") && !low.contains("encrypt"),
            "{mail}"
        );
        assert_eq!(header_call(&mail).as_deref(), Some("OE2WAO"));
        // Betreff in der Box: „Secure Message“ und Mail-ID aus dem Umschlag.
        let subj = outer_subject(&mail);
        let env = find_envelope(&mail).unwrap().unwrap();
        assert_eq!(subj, format!("Secure Message {}", mail_id(&env)));
        assert_eq!(subj.len(), "Secure Message 7F3A-91C2".len());
        assert!(subj.is_ascii());
        assert_eq!(*lines.last().unwrap(), END);
        // Alles außer der deutschen Kopfzeile ist 7 Bit.
        assert!(lines[1..].iter().all(|l| l.is_ascii()));
        let body = &lines[4..lines.len() - 1];
        for (i, l) in body.iter().enumerate() {
            assert!(
                l.bytes()
                    .all(|c| c.is_ascii_uppercase() || (b'2'..=b'7').contains(&c)),
                "{l}"
            );
            if i + 1 < body.len() {
                assert_eq!(l.len(), 64);
            } else {
                assert!((1..=64).contains(&l.len()));
            }
        }
        assert!(!mail.contains('='));
    }
}

#[test]
fn survives_box_mangling() {
    let mail = person_mail(TEXT);
    let body_start = mail.find(BEGIN).unwrap();
    // Box: CRLF, Leerzeichen am Zeilenende, Kleinbuchstaben, andere
    // Umbrüche, Kopfzeile kaputt (Zeichensatz), Text davor und danach.
    let armour: String = mail[body_start..]
        .lines()
        .map(|l| {
            if l.starts_with("-----") {
                format!("{l}  \r\n")
            } else {
                let lower = l.to_ascii_lowercase();
                let (a, b) = lower.split_at(l.len() / 2);
                format!("{a} \r\n {b}\t\r\n")
            }
        })
        .collect();
    let mangled =
        format!("Verschl\u{fffd}sselte hamterm-Nachricht ...\r\n\r\n{armour}\r\n73 de Box\r\n");
    let o = open_person_text(&mangled, &[recipient()]).unwrap();
    assert_eq!((o.subject.as_str(), o.text.as_str()), (SUBJECT, TEXT));
    // Ohne Rüstung: keine verschlüsselte Mail.
    assert!(find_envelope("Hallo, ganz normal.").is_none());
    assert!(!is_encrypted("Hallo"));
    assert!(is_encrypted(&mail));
}

#[test]
fn wrong_key_clear_error() {
    let mail = person_mail(TEXT);
    let other = StationKey::from_bytes(&seq(0x55));
    assert_eq!(
        open_person_text(&mail, &[other]).unwrap_err(),
        OpenError::NotForThisKey
    );
    assert_eq!(
        open_person_text(&mail, &[]).unwrap_err(),
        OpenError::NotForThisKey
    );
    // Alter Schlüssel in der Liste: wird mit versucht.
    let other = StationKey::from_bytes(&seq(0x55));
    assert!(open_person_text(&mail, &[other, recipient()]).is_ok());
    // Gruppe mit falschem Schlüssel.
    let env = find_envelope(&group_mail()).unwrap().unwrap();
    assert_eq!(
        open_group(&env, &seq(0x82)).unwrap_err(),
        OpenError::GroupKeyMissing
    );
    assert_eq!(
        OpenError::NotForThisKey.to_string(),
        "Nicht für diesen Schlüssel"
    );
    assert_eq!(
        OpenError::GroupKeyMissing.to_string(),
        "Gruppenschlüssel fehlt"
    );
}

#[test]
fn tampered_rejected() {
    let env = find_envelope(&person_mail(TEXT)).unwrap().unwrap();
    // Jedes Byte gekippt: nie ein Ergebnis.
    for i in 0..env.len() {
        let mut t = env.clone();
        t[i] ^= 0x01;
        let r = target(&t).and_then(|k| match k {
            Target::Person => open_person(&t, &[recipient()]),
            Target::Group(_) => open_group(&t, &seq(0x81)),
        });
        assert!(r.is_err(), "Byte {i}");
    }
    // Abgeschnitten.
    for n in [0, 1, 2, 33, 34, 49, env.len() - 1] {
        assert!(target(&env[..n])
            .and_then(|_| open_person(&env[..n], &[recipient()]))
            .is_err());
    }
    // Neuere Version.
    let mut t = env.clone();
    t[0] = 2;
    assert_eq!(target(&t).unwrap_err(), OpenError::NewerVersion);
    assert_eq!(
        OpenError::NewerVersion.to_string(),
        "Nachricht einer neueren hamterm-Fassung"
    );
    // Unbekannte Art.
    let mut t = env.clone();
    t[1] = 3;
    assert_eq!(target(&t).unwrap_err(), OpenError::Malformed);
    // Kein base32.
    let bad = format!("{BEGIN}\nAB1!\n{END}");
    assert_eq!(
        find_envelope(&bad).unwrap().unwrap_err(),
        OpenError::Malformed
    );
    // Ohne Ende-Markierung.
    assert_eq!(
        find_envelope(&format!("{BEGIN}\nAAAA\n"))
            .unwrap()
            .unwrap_err(),
        OpenError::Malformed
    );
}

#[test]
fn sender_signature_checked() {
    // Ein Dritter (kennt den Empfängerschlüssel, nicht aber den des
    // Absenders) baut einen Umschlag mit fremder id und eigener Signatur.
    let mallory = StationKey::from_bytes(&seq(0x99));
    let forged = forge_person(&mallory, &sender().public(), &recipient().public());
    assert_eq!(
        open_person(&forged, &[recipient()]).unwrap_err(),
        OpenError::BadSignature
    );
    assert_eq!(
        OpenError::BadSignature.to_string(),
        "Absender nicht bestätigt"
    );
    // Signatur deckt den Empfängerschlüssel: ein Empfänger kann die
    // Nachricht nicht unverändert an Dritte weiterverschlüsseln.
    let third = StationKey::from_bytes(&seq(0x66));
    let env = find_envelope(&person_mail(TEXT)).unwrap().unwrap();
    let reenc = reencrypt_person(&env, &recipient(), &third.public());
    assert_eq!(
        open_person(&reenc, &[third]).unwrap_err(),
        OpenError::BadSignature
    );
    // Gruppe: Signatur deckt Kennung und Nonce (Mitglied kann nicht mit
    // anderer Nonce umverpacken, ohne die Signatur zu brechen).
    let env = find_envelope(&group_mail()).unwrap().unwrap();
    let moved = regroup_with_nonce(&env, &seq(0x81), [7u8; 12]);
    assert_eq!(
        open_group(&moved, &seq(0x81)).unwrap_err(),
        OpenError::BadSignature
    );
}

#[test]
fn compressed_before_encrypt() {
    // 2 KB Text: die Mail ist kleiner als base32 des ungepackten Klartexts.
    let mut text = String::new();
    while text.len() < 2048 {
        text.push_str("Lagemeldung: Strom aus, Wasser vorhanden, Funk über Notstrom. ");
    }
    let mail = person_mail(&text);
    let plain = format!("{SUBJECT}\0{text}");
    let plain_b32 = data_encoding::BASE32_NOPAD.encode(plain.as_bytes()).len();
    assert!(mail.len() < plain_b32, "{} < {plain_b32}", mail.len());
    assert!(mail.len() < text.len());
    let o = open_person_text(&mail, &[recipient()]).unwrap();
    assert_eq!(o.text, text);
}

#[test]
fn unpack_limit_one_megabyte() {
    // Mehr als 1 MB entpackt: abgelehnt (Bombe), genau 1 MB geht.
    let big = "x".repeat(MAX_UNPACKED - SUBJECT.len() - 1);
    let mail = person_mail(&big);
    assert_eq!(
        open_person_text(&mail, &[recipient()]).unwrap().text.len(),
        big.len()
    );
    // Versiegeln lehnt zu große Texte ab.
    let too = "x".repeat(MAX_UNPACKED);
    assert!(seal_person(
        &sender(),
        &letter("OE1XYZ", SUBJECT, &too),
        &recipient().public()
    )
    .is_err());
    // Ein Umschlag mit zu großem Inhalt (von Hand gebaut) wird abgelehnt.
    let env = bomb_person(&sender(), &recipient().public(), MAX_UNPACKED + 1);
    assert_eq!(
        open_person(&env, &[recipient()]).unwrap_err(),
        OpenError::TooLarge
    );
}

#[test]
fn letter_fields_checked() {
    let r = recipient().public();
    let long = "A".repeat(33);
    for (call, addr) in [
        ("OE2WAOXX", "OE1XYZ"),
        ("", "OE1XYZ"),
        ("OE2WAO", ""),
        ("OE2WAO", long.as_str()),
        ("OE2WAO", "Ä"),
    ] {
        let l = Letter {
            sender_call: call,
            address: addr,
            timestamp: TS,
            subject: SUBJECT,
            text: TEXT,
        };
        assert!(seal_person(&sender(), &l, &r).is_err(), "{call} {addr}");
    }
    // SSID und Kleinbuchstaben werden genormt.
    let l = Letter {
        sender_call: "oe2wao-8",
        address: "oe1xyz",
        timestamp: TS,
        subject: SUBJECT,
        text: TEXT,
    };
    let o = open_person_text(&seal_person(&sender(), &l, &r).unwrap(), &[recipient()]).unwrap();
    assert_eq!(
        (o.sender_call.as_str(), o.address.as_str()),
        ("OE2WAO", "OE1XYZ")
    );
    // Schwacher/ungültiger Empfängerschlüssel.
    assert!(seal_person(&sender(), &letter("OE1XYZ", SUBJECT, TEXT), &[0u8; 32]).is_err());
}

// --- Vertrauen, Hinweise, Schlüsselwahl ------------------------------------

fn pk(call: &str, key: [u8; 32], status: TrustStatus, last: i64) -> PeerKey {
    PeerKey {
        call: call.into(),
        pubkey: key,
        status,
        first_seen_ms: 1,
        last_seen_ms: last,
    }
}

#[test]
fn sender_trust_from_store_never_written() {
    let id = sender().public();
    assert_eq!(sender_trust(&[], &id), SenderTrust::Unknown);
    let other = seq(0x77);
    for (st, want) in [
        (TrustStatus::Confirmed, SenderTrust::Confirmed),
        (TrustStatus::Unconfirmed, SenderTrust::Unconfirmed),
        (TrustStatus::Disputed, SenderTrust::Disputed),
        (TrustStatus::Replaced, SenderTrust::Disputed),
    ] {
        assert_eq!(sender_trust(&[pk("OE2WAO", id, st, 1)], &id), want);
    }
    // Rufzeichen bekannt, Schlüssel nicht → strittig.
    assert_eq!(
        sender_trust(&[pk("OE2WAO", other, TrustStatus::Confirmed, 1)], &id),
        SenderTrust::Disputed
    );
}

#[test]
fn hints_for_mismatches() {
    let mail = person_mail(TEXT);
    let o = open_person_text(&mail, &[recipient()]).unwrap();
    assert!(hints(&o, "oe2wao@oe2xzr.aut.eu", Some("OE2WAO"), "oe1xyz").is_empty());
    assert!(hints(&o, "OE2WAO-8 <oe2wao@oe2xzr>", None, "OE1XYZ").is_empty());
    let h = hints(&o, "oe9bad@oe2xzr", Some("OE7XXX"), "OE1ABC");
    assert_eq!(
        h,
        vec![
            Hint::FromMismatch {
                from: "OE9BAD".into()
            },
            Hint::HeaderMismatch {
                header: "OE7XXX".into()
            },
            Hint::AddressMismatch {
                actual: "OE1ABC".into()
            },
        ]
    );
    // Leere Angaben: kein Hinweis.
    assert!(hints(&o, "", None, "").is_empty());
}

#[test]
fn recipient_key_choice() {
    let a = seq(0x10);
    let b = seq(0x20);
    assert_eq!(
        choose_recipient_key(&[]).unwrap_err(),
        KeyChoiceError::NoKey
    );
    assert_eq!(
        choose_recipient_key(&[pk("OE1XYZ", a, TrustStatus::Replaced, 5)]).unwrap_err(),
        KeyChoiceError::NoKey
    );
    // Ein strittiger Schlüssel sperrt, bis der Nutzer entscheidet.
    assert_eq!(
        choose_recipient_key(&[
            pk("OE1XYZ", a, TrustStatus::Confirmed, 5),
            pk("OE1XYZ", b, TrustStatus::Disputed, 9)
        ])
        .unwrap_err(),
        KeyChoiceError::Disputed
    );
    // Mehrere gültige: der zuletzt gesehene.
    let keys = [
        pk("OE1XYZ", a, TrustStatus::Confirmed, 5),
        pk("OE1XYZ", b, TrustStatus::Unconfirmed, 9),
        pk("OE1XYZ", seq(0x30), TrustStatus::Replaced, 20),
    ];
    let k = choose_recipient_key(&keys).unwrap();
    assert_eq!(k.pubkey, b);
}
