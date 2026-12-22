//! Tests der Verschlüsselung im hamterm-Modus (Protokoll 9.6–9.8) mit zwei
//! Engines ohne Netz (`duo`): Anfrage, Antworten mit allen Grundcodes,
//! Umschaltpunkte, Kreuzungsfenster, Wettlauf, Sperre nach Ende durch die
//! Gegenstelle, Dateien und Gruppenschlüssel.

use std::path::PathBuf;

use hamterm_ax25::{Frame, LinkParams};

use super::duo::{duo_prep2, duo_v3, hamterm_infos, notes_of, Duo, Side, Sta};
use super::enc::{ENC_ANSWER_MS, MSG_EMERGENCY_OFF, MSG_ENC_DISPUTED, MSG_PLAIN_LOCKED};
use super::{offer_ms, HState, HamtermNote, SecurityInfo};
use crate::engine::{
    CommandReply, EncMethod, EncryptionInfo, Event, TransferDirection, TransferProtocol,
    TransferState, TxCompression,
};
use crate::hmode::frame::{self, Block, BlockDecoder, Piece, CH_CHAT, CH_CONTROL, CH_FILE};
use crate::hmode::sec::{EncKey, CH_SEC, CTRL_ENC_REQ};
use crate::store::TrustStatus;

const STATION: EncryptionInfo = EncryptionInfo {
    method: EncMethod::Station,
    group: None,
    group_id: None,
};

fn emergency(e: &mut crate::engine::state::Engine, auto: bool) {
    let em = &mut e.settings.advanced.emergency;
    em.enabled = true;
    em.legal_ack_at = Some(1_700_000_000);
    em.auto_accept_encryption = auto;
}

/// Paar mit Version 3; Notfallfunktionen je Seite, B nimmt ggf. automatisch an.
fn enc_duo(a: &Sta, b: &Sta, em_a: bool, em_b: bool, auto_b: bool) -> Duo {
    let mut d = duo_prep2(
        |_| {},
        |_| {},
        |_, _| true,
        LinkParams::default(),
        |e| {
            a.apply(e);
            if em_a {
                emergency(e, false);
            }
        },
        |e| {
            b.apply(e);
            if em_b {
                emergency(e, auto_b);
            }
        },
    );
    d.events(Side::A);
    d.events(Side::B);
    d
}

/// Paar, bei dem die Verschlüsselung mit dem Stationsschlüssel schon läuft.
fn encrypted_duo(a: &Sta, b: &Sta) -> Duo {
    let mut d = enc_duo(a, b, true, true, true);
    d.a.hm_enc_request(d.sa, None).unwrap();
    d.pump();
    d.events(Side::A);
    d.events(Side::B);
    d
}

fn sec(ev: &[Event]) -> SecurityInfo {
    *hamterm_infos(ev)
        .pop()
        .and_then(|i| i.security)
        .expect("Sicherheit gemeldet")
}

/// Aktueller Stand einer Seite (meldet sofort, ohne auf die Zählermeldung zu warten).
fn sec_now(d: &mut Duo, side: Side) -> SecurityInfo {
    let id = d.sid(side);
    d.eng(side).hm_emit(id, None, Default::default());
    sec(&d.events(side))
}

/// Empfangener Text mit Schlüssel und Warnung „unverschlüsselt empfangen“.
fn data_of(ev: &[Event]) -> Vec<(String, Option<EncryptionInfo>, bool)> {
    ev.iter()
        .filter_map(|e| match e {
            Event::SessionData {
                text,
                encryption,
                unencrypted,
                ..
            } => Some((text.clone(), encryption.clone(), *unencrypted)),
            _ => None,
        })
        .collect()
}

fn blocks(info: &[u8]) -> Vec<Block> {
    let mut dec = BlockDecoder::new();
    let mut v = dec.push(info, 0);
    v.extend(dec.flush());
    v.into_iter()
        .filter_map(|p| match p {
            Piece::Block(b) => Some(b),
            Piece::Text(_) => None,
        })
        .collect()
}

fn wire_blocks(d: &Duo, side: Side, from: usize) -> Vec<Block> {
    d.iframes_from(side, from)
        .iter()
        .flat_map(|i| blocks(i))
        .collect()
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

fn locked(ev: &[Event]) -> bool {
    hamterm_infos(ev).last().expect("Hamterm").plaintext_locked
}

fn group(name: &str) -> EncryptionInfo {
    EncryptionInfo {
        method: EncMethod::Group,
        group: Some(name.into()),
        group_id: None,
    }
}

/// Wie `group`, mit Kennung (hex).
fn group_with(name: &str, id: [u8; 4]) -> EncryptionInfo {
    EncryptionInfo {
        group_id: Some(id.iter().map(|b| format!("{b:02x}")).collect()),
        ..group(name)
    }
}

// --- Anfrage und Antwort --------------------------------------------------

#[tokio::test(start_paused = true)]
async fn enc_request_ack_both_encrypt() {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = enc_duo(&a, &b, true, true, false);
    assert_eq!(d.a.hm_enc_request(d.sa, None), Ok(CommandReply::None));
    let ia = sec(&d.events(Side::A));
    assert_eq!(ia.enc_pending, Some(STATION), "Anfrage offen");
    assert_eq!(ia.encryption, None, "noch nicht verschlüsselt");
    d.pump();
    // B fragt seinen Nutzer („OE2WAO möchte verschlüsseln“).
    let ib = sec(&d.events(Side::B));
    assert_eq!(ib.enc_request, Some(STATION));
    assert_eq!(ib.encryption, None);
    assert_eq!(d.b.hm_enc_answer(d.sb, true), Ok(CommandReply::None));
    d.pump();
    let (ea, eb) = (d.events(Side::A), d.events(Side::B));
    for ev in [&ea, &eb] {
        assert!(
            notes_of(ev).contains(&HamtermNote::EncOn {
                by: "OE2WAO".into(),
                encryption: STATION
            }),
            "{:?}",
            notes_of(ev)
        );
        let s = sec(ev);
        assert_eq!(s.encryption, Some(STATION));
        assert_eq!((s.enc_pending, s.enc_request), (None, None));
    }
    // Ab jetzt nur SEC-Blöcke für Chat; der Klartext steht nicht im Mitschnitt.
    let from = d.log.len();
    d.a.send_user(d.sa, "Geheimer Text 4711\n").unwrap();
    d.b.send_user(d.sb, "Antwort 0815\n").unwrap();
    d.pump();
    for side in [Side::A, Side::B] {
        let infos = d.iframes_from(side, from);
        assert!(!infos.is_empty());
        for i in &infos {
            assert!(!contains(i, b"Geheimer") && !contains(i, b"4711"), "{i:?}");
            assert!(!contains(i, b"Antwort") && !contains(i, b"0815"), "{i:?}");
        }
        let bl = wire_blocks(&d, side, from);
        assert!(
            bl.iter().all(|b| b.channel == CH_SEC && b.kind == CH_CHAT),
            "{bl:?}"
        );
    }
    assert_eq!(
        data_of(&d.events(Side::B)),
        vec![("Geheimer Text 4711\n".to_string(), Some(STATION), false)]
    );
    let ea = d.events(Side::A);
    assert_eq!(
        data_of(&ea),
        vec![("Antwort 0815\n".to_string(), Some(STATION), false)]
    );
    assert!(notes_of(&ea).is_empty(), "{:?}", notes_of(&ea));
}

#[tokio::test(start_paused = true)]
async fn enc_refused_when_peer_emergency_off() {
    let (a, b) = (Sta::new(), Sta::new());
    // Eigene Notfallfunktionen aus: keine Anfrage möglich.
    let mut d = enc_duo(&a, &b, false, true, true);
    assert_eq!(
        d.a.hm_enc_request(d.sa, None),
        Err(MSG_EMERGENCY_OFF.to_string())
    );
    // Gegenstelle aus: automatisch ENC_NO 1, nie eine Rückfrage.
    let mut d = enc_duo(&a, &b, true, false, false);
    d.a.hm_enc_request(d.sa, None).unwrap();
    d.pump();
    let ea = d.events(Side::A);
    assert!(notes_of(&ea).contains(&HamtermNote::EncRefused { reason: 1 }));
    let s = sec(&ea);
    assert_eq!((s.encryption, s.enc_pending), (None, None));
    assert_eq!(sec(&d.events(Side::B)).enc_request, None);
}

#[tokio::test(start_paused = true)]
async fn enc_refused_disputed() {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = enc_duo(&a, &b, true, true, true);
    // B führt A's Schlüssel als strittig (frisch aus dem Speicher, ohne
    // `PeerTrustChanged`): ENC_NO 2.
    b.store
        .with(|s| s.key_set_status("OE2WAO", &a.public(), TrustStatus::Replaced))
        .unwrap();
    d.a.hm_enc_request(d.sa, None).unwrap();
    d.pump();
    assert!(notes_of(&d.events(Side::A)).contains(&HamtermNote::EncRefused { reason: 2 }));
    // Eigene Seite führt B als strittig: keine Anfrage (Vertrauen frisch gelesen).
    a.store
        .with(|s| s.key_set_status("OE5DXL", &b.public(), TrustStatus::Replaced))
        .unwrap();
    assert_eq!(
        d.a.hm_enc_request(d.sa, None),
        Err(MSG_ENC_DISPUTED.to_string())
    );
}

#[tokio::test(start_paused = true)]
async fn enc_user_reject() {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = enc_duo(&a, &b, true, true, false);
    d.a.hm_enc_request(d.sa, None).unwrap();
    d.pump();
    d.b.hm_enc_answer(d.sb, false).unwrap();
    d.pump();
    assert!(notes_of(&d.events(Side::A)).contains(&HamtermNote::EncRefused { reason: 4 }));
    assert_eq!(sec(&d.events(Side::B)).enc_request, None, "Dialog zu");
    // Ohne offene Anfrage gibt es nichts zu beantworten.
    assert!(d.b.hm_enc_answer(d.sb, true).is_err());
}

#[tokio::test(start_paused = true)]
async fn enc_timeout() {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = enc_duo(&a, &b, true, true, false);
    d.a.hm_enc_request(d.sa, None).unwrap();
    d.pump();
    d.events(Side::B);
    d.run_for(ENC_ANSWER_MS - 1000).await;
    assert!(notes_of(&d.events(Side::A)).is_empty());
    assert_eq!(
        sec_now(&mut d, Side::B).enc_request,
        Some(STATION),
        "noch offen"
    );
    d.run_for(2000).await;
    // Beide Oberflächen melden „keine Antwort“ (Grund 5).
    let (ea, eb) = (d.events(Side::A), d.events(Side::B));
    assert!(notes_of(&ea).contains(&HamtermNote::EncRefused { reason: 5 }));
    assert!(notes_of(&eb).contains(&HamtermNote::EncRefused { reason: 5 }));
    assert_eq!(sec(&eb).enc_request, None);
    assert_eq!(sec(&ea).enc_pending, None);
    // Eine späte Entscheidung findet keine Anfrage mehr.
    assert!(d.b.hm_enc_answer(d.sb, true).is_err());
}

#[tokio::test(start_paused = true)]
async fn enc_auto_accept() {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = enc_duo(&a, &b, true, true, true);
    d.a.hm_enc_request(d.sa, None).unwrap();
    d.pump();
    let eb = d.events(Side::B);
    assert!(hamterm_infos(&eb)
        .iter()
        .all(|i| i.security.as_ref().is_none_or(|s| s.enc_request.is_none())));
    assert_eq!(sec(&eb).encryption, Some(STATION));
    assert_eq!(sec(&d.events(Side::A)).encryption, Some(STATION));
}

#[tokio::test(start_paused = true)]
async fn enc_not_before_v3_handshake() {
    let (a, b) = (Sta::new(), Sta::new());
    // Gegenstelle mit Version 2: keine Signatur, keine Verschlüsselung.
    let mut d = duo_prep2(
        |_| {},
        |_| {},
        |_, _| true,
        LinkParams::default(),
        |e| {
            a.apply(e);
            emergency(e, false);
        },
        |e| {
            b.apply(e);
            e.mode_version = 2;
        },
    );
    assert!(d.a.hm_enc_request(d.sa, None).is_err());
}

// --- Ende der Verschlüsselung --------------------------------------------

#[tokio::test(start_paused = true)]
async fn enc_off_by_peer_locks_plaintext() {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = encrypted_duo(&a, &b);
    d.b.hm_enc_off(d.sb).unwrap();
    d.pump();
    let (ea, eb) = (d.events(Side::A), d.events(Side::B));
    assert!(notes_of(&ea).contains(&HamtermNote::EncOff {
        by: "OE5DXL".into()
    }));
    assert!(notes_of(&eb).contains(&HamtermNote::EncOff {
        by: "OE5DXL".into()
    }));
    assert_eq!(sec(&ea).encryption, None, "sofort „aus“");
    assert!(locked(&ea), "A gesperrt");
    assert!(!locked(&eb), "B hat selbst ausgeschaltet");
    // A's Eingabe wird nicht gesendet, auch keine Datei.
    let from = d.log.len();
    assert_eq!(
        d.a.send_user(d.sa, "darf nicht raus\n"),
        Err(MSG_PLAIN_LOCKED.to_string())
    );
    let p = d.dir.path().join("x.txt");
    std::fs::write(&p, b"inhalt").unwrap();
    assert_eq!(
        d.a.send_file(d.sa, &p, TxCompression::None, TransferProtocol::Hamterm),
        Err(MSG_PLAIN_LOCKED.to_string())
    );
    d.pump();
    assert!(d.iframes_from(Side::A, from).is_empty(), "nichts gesendet");
    // B schreibt im Klartext (mit Prüfzeichen); A ist auch Klartext: keine Warnung.
    d.b.send_user(d.sb, "wieder offen\n").unwrap();
    d.pump();
    assert_eq!(
        data_of(&d.events(Side::A)),
        vec![("wieder offen\n".to_string(), None, false)]
    );
    // Nach der Bestätigung geht A's Eingabe im Klartext hinaus.
    d.a.hm_confirm_plaintext(d.sa).unwrap();
    assert!(!locked(&d.events(Side::A)));
    let from = d.log.len();
    d.a.send_user(d.sa, "klar\n").unwrap();
    d.pump();
    let bl = wire_blocks(&d, Side::A, from);
    assert!(bl.iter().any(|b| b.channel == CH_CHAT), "{bl:?}");
    assert!(bl.iter().all(|b| b.channel != CH_SEC));
    assert_eq!(
        data_of(&d.events(Side::B)),
        vec![("klar\n".to_string(), None, false)]
    );
}

#[tokio::test(start_paused = true)]
async fn enc_mode_end_locks() {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = encrypted_duo(&a, &b);
    // B beendet den Modus (BYE): A's Verschlüsselung endet mit, Eingabe gesperrt.
    d.b.hm_end(d.sb, "Test", true);
    d.pump();
    let (ea, eb) = (d.events(Side::A), d.events(Side::B));
    assert!(notes_of(&ea).contains(&HamtermNote::EncEnded));
    assert!(locked(&ea));
    assert!(
        locked(&eb),
        "auch B: Modusende bei laufender Verschlüsselung"
    );
    assert!(matches!(d.a.sessions[&d.sa].hmode, HState::Off));
    assert_eq!(
        d.a.send_user(d.sa, "x\n"),
        Err(MSG_PLAIN_LOCKED.to_string())
    );
    d.a.hm_confirm_plaintext(d.sa).unwrap();
    assert!(d.a.send_user(d.sa, "x\n").is_ok());
}

#[tokio::test(start_paused = true)]
async fn emergency_switched_off_ends_encryption() {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = encrypted_duo(&a, &b);
    d.a.settings.advanced.emergency.enabled = false;
    d.a.hm_emergency_switched_off();
    d.pump();
    let (ea, eb) = (d.events(Side::A), d.events(Side::B));
    assert_eq!(sec(&ea).encryption, None);
    assert!(!locked(&ea), "eigene Entscheidung: keine Sperre");
    assert!(locked(&eb), "Gegenstelle: Sperre");
    assert!(notes_of(&eb).contains(&HamtermNote::EncOff {
        by: "OE2WAO".into()
    }));
    // Eine neue Anfrage geht nicht mehr.
    assert_eq!(
        d.a.hm_enc_request(d.sa, None),
        Err(MSG_EMERGENCY_OFF.to_string())
    );
}

#[tokio::test(start_paused = true)]
async fn emergency_off_refuses_pending_peer_request() {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = enc_duo(&a, &b, true, true, false);
    d.a.hm_enc_request(d.sa, None).unwrap();
    d.pump();
    d.b.settings.advanced.emergency.enabled = false;
    d.b.hm_emergency_switched_off();
    d.pump();
    assert!(notes_of(&d.events(Side::A)).contains(&HamtermNote::EncRefused { reason: 1 }));
    assert_eq!(sec(&d.events(Side::B)).enc_request, None);
}

#[tokio::test(start_paused = true)]
async fn disputed_during_encryption_ends_and_locks() {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = encrypted_duo(&a, &b);
    a.store
        .with(|s| s.key_set_status("OE5DXL", &b.public(), TrustStatus::Replaced))
        .unwrap();
    d.a.hm_peer_trust_changed("OE5DXL").unwrap();
    d.pump();
    let (ea, eb) = (d.events(Side::A), d.events(Side::B));
    assert_eq!(sec(&ea).encryption, None);
    assert!(locked(&ea) && locked(&eb));
}

// --- Umschaltpunkte, Kreuzungsfenster, Wettlauf --------------------------

#[tokio::test(start_paused = true)]
async fn crossing_plaintext_after_ack_is_warned() {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = enc_duo(&a, &b, true, true, true);
    // A's Chat kreuzt B's ENC_ACK: Klartext, bei B schon verschlüsselt.
    d.a.hm_enc_request(d.sa, None).unwrap();
    d.a.send_user(d.sa, "kreuzt\n").unwrap();
    d.pump();
    assert_eq!(
        data_of(&d.events(Side::B)),
        vec![("kreuzt\n".to_string(), None, true)],
        "angenommen, aber gewarnt"
    );
}

#[tokio::test(start_paused = true)]
async fn crossing_sec_after_off_still_readable_then_window_closes() {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = encrypted_duo(&a, &b);
    // B schaltet aus, A's verschlüsselter Chat kreuzt das ENC_OFF.
    d.b.hm_enc_off(d.sb).unwrap();
    d.a.send_user(d.sa, "noch geheim\n").unwrap();
    d.pump();
    assert_eq!(
        data_of(&d.events(Side::B)),
        vec![("noch geheim\n".to_string(), Some(STATION), false)]
    );
    // Nach Ablauf des Fensters nimmt B den alten Schlüssel nie mehr an.
    let wait = offer_ms(d.b.sessions[&d.sb].link.params());
    d.run_for(wait + 1000).await;
    d.events(Side::B);
    d.a.hm_confirm_plaintext(d.sa).unwrap();
    d.a.hm_enc_force_tx(d.sa, Some(EncKey::Station));
    d.a.send_user(d.sa, "zu spät\n").unwrap();
    d.pump();
    let eb = d.events(Side::B);
    assert!(data_of(&eb).is_empty(), "nie als Text");
    assert!(notes_of(&eb).contains(&HamtermNote::SecUnreadable));
}

#[tokio::test(start_paused = true)]
async fn sec_under_non_active_key_is_unreadable() {
    let (a, b) = (Sta::new(), Sta::new());
    let key = [7u8; 32];
    let gid = a.store.add_group("Notfunk", &key);
    b.store.add_group("Notfunk", &key);
    let mut d = enc_duo(&a, &b, true, true, true);
    d.a.hm_enc_request(d.sa, Some(gid)).unwrap();
    d.pump();
    d.events(Side::A);
    // B sendet (regelwidrig) unter dem Stationsschlüssel, angenommen ist die Gruppe.
    d.b.hm_enc_force_tx(d.sb, Some(EncKey::Station));
    d.b.send_user(d.sb, "falscher Schlüssel\n").unwrap();
    d.pump();
    let ea = d.events(Side::A);
    assert!(data_of(&ea).is_empty(), "nie als verschlüsselt angezeigt");
    assert!(notes_of(&ea).contains(&HamtermNote::SecUnreadable));
    assert_eq!(sec_now(&mut d, Side::A).tag_failures, 1);
    // Zurück unter der Gruppe: der nicht lesbare Block hat B's Zähler
    // verbraucht – Lücke 1 (9.5). Der gepackte Chat danach passt nicht mehr
    // zum gesperrten Verlauf: Modusende „Kompressionsfehler“, nie falscher Text.
    d.b.hm_enc_force_tx(d.sb, Some(EncKey::Group(gid)));
    d.b.send_user(d.sb, "richtig\n").unwrap();
    d.pump();
    let ea = d.events(Side::A);
    assert!(notes_of(&ea).contains(&HamtermNote::BlocksMissing { count: 1 }));
    assert!(data_of(&ea)
        .iter()
        .all(|(_, e, _)| e.as_ref().is_none_or(|e| e.method == EncMethod::Group)));
}

#[tokio::test(start_paused = true)]
async fn group_label_per_block() {
    let (a, b) = (Sta::new(), Sta::new());
    let key = [8u8; 32];
    let gid = a.store.add_group("Notfunk", &key);
    b.store.add_group("Notfunk", &key);
    let mut d = enc_duo(&a, &b, true, true, true);
    d.a.hm_enc_request(d.sa, Some(gid)).unwrap();
    d.pump();
    d.events(Side::A);
    d.b.send_user(d.sb, "richtig\n").unwrap();
    d.pump();
    assert_eq!(
        data_of(&d.events(Side::A)),
        vec![(
            "richtig\n".to_string(),
            Some(group_with("Notfunk", gid)),
            false
        )]
    );
}

#[tokio::test(start_paused = true)]
async fn enc_ack_race_after_own_timeout_discards_without_cascade() {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = enc_duo(&a, &b, true, true, false);
    d.a.hm_enc_request(d.sa, None).unwrap();
    d.pump();
    // B nimmt an und schreibt gleich verschlüsselt – beides bleibt unterwegs,
    // während A aufgibt (Zeitablauf) und ENC_OFF sendet.
    d.b.hm_enc_answer(d.sb, true).unwrap();
    d.b.send_user(d.sb, "spaet\n").unwrap();
    let wait = offer_ms(d.a.sessions[&d.sa].link.params());
    tokio::time::advance(std::time::Duration::from_millis(ENC_ANSWER_MS + wait + 1)).await;
    d.a.tick();
    d.pump();
    let ea = d.events(Side::A);
    let notes = notes_of(&ea);
    assert!(
        notes.contains(&HamtermNote::EncRefused { reason: 5 }),
        "{notes:?}"
    );
    assert!(notes.contains(&HamtermNote::SecDiscarded), "{notes:?}");
    assert!(
        !notes
            .iter()
            .any(|n| matches!(n, HamtermNote::BlocksMissing { .. })),
        "{notes:?}"
    );
    assert!(data_of(&ea).is_empty(), "verworfen, nie angezeigt");
    assert_eq!(sec(&ea).encryption, None);
    assert_eq!(sec(&ea).tag_failures, 0);
    // B hat A's ENC_OFF bekommen: aus und gesperrt; nach Bestätigung Klartext.
    let eb = d.events(Side::B);
    assert_eq!(sec(&eb).encryption, None);
    assert!(locked(&eb));
    d.b.hm_confirm_plaintext(d.sb).unwrap();
    d.b.send_user(d.sb, "klar\n").unwrap();
    d.pump();
    let ea = d.events(Side::A);
    assert_eq!(data_of(&ea), vec![("klar\n".to_string(), None, false)]);
    assert!(notes_of(&ea).is_empty(), "{:?}", notes_of(&ea));
}

#[tokio::test(start_paused = true)]
async fn unverified_enc_ctrl_never_changes_state() {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = enc_duo(&a, &b, true, true, true);
    d.a.hm_enc_request(d.sa, None).unwrap();
    // ENC_REQ mit falschem Prüfzeichen unterwegs.
    d.pump_with(|s, f: &mut Frame| {
        if s == Side::A {
            let mut out = Vec::new();
            let mut dec = BlockDecoder::new();
            let mut p = dec.push(&f.info, 0);
            p.extend(dec.flush());
            for piece in p {
                match piece {
                    Piece::Block(mut b) if (b.channel, b.kind) == (CH_CONTROL, CTRL_ENC_REQ) => {
                        let n = b.payload.len();
                        b.payload[n - 1] ^= 1;
                        out.extend(frame::encode(&b).unwrap());
                    }
                    Piece::Block(b) => out.extend(frame::encode(&b).unwrap()),
                    Piece::Text(t) => out.extend(t),
                }
            }
            f.info = out;
        }
        true
    });
    let s = sec_now(&mut d, Side::B);
    assert_eq!(s.encryption, None, "keine Annahme");
    assert_eq!(s.tag_failures, 1);
}

#[tokio::test(start_paused = true)]
async fn crossed_requests_initiator_wins() {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = enc_duo(&a, &b, true, true, false);
    {
        // A automatisch annehmend: so würde eine fälschlich angenommene
        // Anfrage von B sofort sichtbar.
        emergency(&mut d.a, true);
    }
    d.a.hm_enc_request(d.sa, None).unwrap();
    d.b.hm_enc_request(d.sb, None).unwrap();
    d.pump();
    let (ea, eb) = (d.events(Side::A), d.events(Side::B));
    assert_eq!(sec(&ea).enc_pending, Some(STATION), "A wartet auf B");
    assert_eq!(sec(&ea).encryption, None, "B's Anfrage verworfen");
    let ib = sec(&eb);
    assert_eq!(ib.enc_pending, None, "B zieht zurück");
    assert_eq!(ib.enc_request, Some(STATION), "B beantwortet A");
}

// --- Dateien, Gruppen, Aufwand -------------------------------------------

#[tokio::test(start_paused = true)]
async fn file_encrypted_during_transfer() {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = enc_duo(&a, &b, true, true, true);
    // Zufällige Daten (ungepackt), damit viele DATA-Blöcke laufen.
    let mut x: u32 = 12345;
    let bytes: Vec<u8> = (0..12_000)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 24) as u8
        })
        .collect();
    let p: PathBuf = d.dir.path().join("daten.bin");
    std::fs::write(&p, &bytes).unwrap();
    let from = d.log.len();
    d.a.send_file(d.sa, &p, TxCompression::None, TransferProtocol::Hamterm)
        .unwrap();
    // Umschalten mitten in der Übertragung (ab dem nächsten Block).
    d.a.hm_enc_request(d.sa, None).unwrap();
    d.run_for(60_000).await;
    let eb = d.events(Side::B);
    let rx = eb
        .iter()
        .rev()
        .filter_map(|e| match e {
            Event::Transfer { transfer, .. } if transfer.direction == TransferDirection::Rx => {
                Some(transfer.clone())
            }
            _ => None,
        })
        .next()
        .expect("Empfang");
    assert_eq!(rx.state, TransferState::Done, "{rx:?}");
    assert_eq!(rx.crc_ok, Some(true));
    assert_eq!(std::fs::read(&rx.path).unwrap(), bytes);
    let bl = wire_blocks(&d, Side::A, from);
    let plain = bl
        .iter()
        .filter(|b| (b.channel, b.kind) == (CH_FILE, 3))
        .count();
    let sealed: Vec<&Block> = bl
        .iter()
        .filter(|b| (b.channel, b.kind) == (CH_SEC, CH_FILE))
        .collect();
    assert!(plain >= 1, "Anfang im Klartext");
    assert!(sealed.len() > 10, "Rest verschlüsselt");
    // Größen: L ≤ min(250, paclen − 6), innere Nutzdaten = L − 17.
    let max = 250.min(d.a.sessions[&d.sa].link.paclen() - 6);
    assert!(bl.iter().all(|b| b.payload.len() <= max));
    assert!(
        sealed.iter().any(|b| b.payload.len() == max),
        "volle Blöcke"
    );
    // Nach dem Umschalten kein Klartext-DATA mehr.
    let first_sec = bl.iter().position(|b| b.channel == CH_SEC).unwrap();
    assert!(bl[first_sec..]
        .iter()
        .all(|b| (b.channel, b.kind) != (CH_FILE, 3)));
    // Gekreuzte Klartext-Dateiblöcke höchstens einmal gewarnt.
    assert!(
        notes_of(&eb)
            .iter()
            .filter(|n| **n == HamtermNote::UnencryptedFile)
            .count()
            <= 1
    );
}

#[tokio::test(start_paused = true)]
async fn group_key_session() {
    let (a, b) = (Sta::new(), Sta::new());
    let key = [42u8; 32];
    let gid = a.store.add_group("OEVSV Notfunk", &key);
    assert_eq!(b.store.add_group("OEVSV Notfunk", &key), gid);
    let mut d = enc_duo(&a, &b, true, true, false);
    d.a.hm_enc_request(d.sa, Some(gid)).unwrap();
    d.pump();
    // Die Rückfrage nennt den Gruppennamen.
    let g = group_with("OEVSV Notfunk", gid);
    assert_eq!(sec(&d.events(Side::B)).enc_request, Some(g.clone()));
    d.b.hm_enc_answer(d.sb, true).unwrap();
    d.pump();
    assert_eq!(sec(&d.events(Side::A)).encryption, Some(g.clone()));
    let from = d.log.len();
    d.a.send_user(d.sa, "Lagemeldung\n").unwrap();
    d.pump();
    assert!(wire_blocks(&d, Side::A, from)
        .iter()
        .all(|b| b.channel == CH_SEC));
    assert_eq!(
        data_of(&d.events(Side::B)),
        vec![("Lagemeldung\n".to_string(), Some(g), false)]
    );
}

#[tokio::test(start_paused = true)]
async fn group_unknown_refused() {
    let (a, b) = (Sta::new(), Sta::new());
    let gid = a.store.add_group("Nur A", &[9u8; 32]);
    let mut d = enc_duo(&a, &b, true, true, true);
    // Eigene unbekannte Gruppe: Fehler, nichts gesendet.
    assert!(d.a.hm_enc_request(d.sa, Some([1, 2, 3, 4])).is_err());
    d.a.hm_enc_request(d.sa, Some(gid)).unwrap();
    d.pump();
    assert!(notes_of(&d.events(Side::A)).contains(&HamtermNote::EncRefused { reason: 3 }));
    assert_eq!(sec(&d.events(Side::B)).encryption, None);
}

#[tokio::test(start_paused = true)]
async fn sec_chat_crossing_bye_is_opened_in_tail() {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = encrypted_duo(&a, &b);
    d.a.send_user(d.sa, "im Nachlauf\n").unwrap();
    d.b.hm_end(d.sb, "Test", true);
    d.pump();
    let eb = d.events(Side::B);
    assert_eq!(
        data_of(&eb),
        vec![("im Nachlauf\n".to_string(), Some(STATION), false)]
    );
}

#[tokio::test(start_paused = true)]
async fn budget_enc_overhead() {
    // 40 Zeichen: verschlüsselt +9 Byte gegenüber signiert (9.7), also
    // höchstens 16 Byte mehr je Nachricht. Das Budget „Verschlüsselung ≤ 16
    // Byte zusätzlich“ gilt nach §9.7 gegenüber der signierten Nachricht
    // (in Version 3 ist die Signatur immer an), nicht gegenüber Version 2.
    let line = "Hallo Mike, wie geht es dir heute? 73 de";
    assert_eq!(line.len(), 40);
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = duo_v3(&a, &b);
    let from = d.log.len();
    d.a.send_user(d.sa, &format!("{line}\n")).unwrap();
    d.pump();
    let signed = d.iframes_from(Side::A, from)[0].len();
    let mut d = encrypted_duo(&a, &b);
    let from = d.log.len();
    d.a.send_user(d.sa, &format!("{line}\n")).unwrap();
    d.pump();
    let f = d.iframes_from(Side::A, from);
    assert_eq!(f.len(), 1);
    let enc = f[0].len();
    assert_eq!(enc, signed + 9, "signiert {signed}, verschlüsselt {enc}");
    assert!(enc - signed <= 16);
    assert!(signed <= 41, "signiert nicht größer als Klartext");
}

// --- Fix-Runde 1 ----------------------------------------------------------

/// Index des ersten Frames von `side`, der einen Block `channel`/`kind` trägt.
fn first_frame_with(d: &Duo, side: Side, channel: u8, kind: u8) -> Option<usize> {
    d.log.iter().position(|(s, f)| {
        *s == side
            && blocks(&f.info)
                .iter()
                .any(|b| (b.channel, b.kind) == (channel, kind))
    })
}

/// Klartext-DATA/END und SEC-Dateiblöcke von `side` ab Frame `from`.
fn file_data_from(d: &Duo, side: Side, from: usize) -> (usize, usize) {
    let bl: Vec<Block> = d.log[from..]
        .iter()
        .filter(|(s, f)| *s == side && matches!(f.control, hamterm_ax25::Control::I { .. }))
        .flat_map(|(_, f)| blocks(&f.info))
        .collect();
    let plain = bl
        .iter()
        .filter(|b| matches!((b.channel, b.kind), (CH_FILE, 3 | 4)))
        .count();
    let sealed = bl
        .iter()
        .filter(|b| (b.channel, b.kind) == (CH_SEC, CH_FILE))
        .count();
    (plain, sealed)
}

fn rx_done(ev: &[Event]) -> Option<crate::engine::TransferInfo> {
    ev.iter().rev().find_map(|e| match e {
        Event::Transfer { transfer, .. }
            if transfer.direction == TransferDirection::Rx
                && transfer.state == TransferState::Done =>
        {
            Some(transfer.clone())
        }
        _ => None,
    })
}

fn random_file(d: &Duo, len: usize) -> (PathBuf, Vec<u8>) {
    let mut x: u32 = 777;
    let bytes: Vec<u8> = (0..len)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 24) as u8
        })
        .collect();
    let p = d.dir.path().join("lage.bin");
    std::fs::write(&p, &bytes).unwrap();
    (p, bytes)
}

/// Gemeinsamer Ablauf: verschlüsselte Übertragung A→B läuft, dann endet die
/// Verschlüsselung bei A ohne eigenes Zutun (`end`). A sendet keine DATA/END
/// mehr, bis „Klartext senden“; danach kommt die Datei vollständig an.
async fn file_pauses_until_confirm(end: impl FnOnce(&mut Duo, &Sta, &Sta), marker: (Side, u8, u8)) {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = encrypted_duo(&a, &b);
    let (p, bytes) = random_file(&d, 20_000);
    d.a.send_file(d.sa, &p, TxCompression::None, TransferProtocol::Hamterm)
        .unwrap();
    d.pump();
    let before = file_data_from(&d, Side::A, 0);
    end(&mut d, &a, &b);
    d.run_for(10_000).await;
    let ea = d.events(Side::A);
    assert!(locked(&ea), "A gesperrt");
    assert!(
        notes_of(&ea).contains(&HamtermNote::FileTxPaused),
        "{:?}",
        notes_of(&ea)
    );
    let from = first_frame_with(&d, marker.0, marker.1, marker.2).expect("ENC_OFF im Mitschnitt");
    // Das Frame mit ENC_OFF bestätigt zugleich frühere Blöcke: A schiebt beim
    // Verbuchen dieser Bestätigung (vor dem Lesen des ENC_OFF) höchstens ein
    // Fenster nach – noch verschlüsselt. Danach nichts mehr, nie Klartext.
    let (plain, sealed) = file_data_from(&d, Side::A, from + 1);
    assert_eq!(plain, 0, "kein Klartext-DATA/END (vorher {before:?})");
    assert!(
        sealed < usize::from(hamterm_ax25::LinkParams::default().maxframe),
        "nach dem Ende der Verschlüsselung keine weiteren Dateiblöcke: {sealed}"
    );
    let mark = d.log.len();
    d.run_for(30_000).await;
    assert_eq!(file_data_from(&d, Side::A, mark), (0, 0), "angehalten");
    assert!(rx_done(&d.events(Side::B)).is_none(), "noch nicht fertig");
    // Bestätigt: der Rest geht im Klartext (mit Prüfzeichen) hinaus.
    let from = d.log.len();
    d.a.hm_confirm_plaintext(d.sa).unwrap();
    d.run_for(60_000).await;
    let bl = wire_blocks(&d, Side::A, from);
    assert!(
        bl.iter().any(|b| (b.channel, b.kind) == (CH_FILE, 3)),
        "Rest im Klartext"
    );
    assert!(bl.iter().all(|b| b.channel != CH_SEC));
    let rx = rx_done(&d.events(Side::B)).expect("Datei angekommen");
    assert_eq!(rx.crc_ok, Some(true));
    assert_eq!(std::fs::read(&rx.path).unwrap(), bytes);
}

#[tokio::test(start_paused = true)]
async fn enc_off_by_peer_during_file_transfer() {
    file_pauses_until_confirm(
        |d, _, _| {
            d.b.hm_enc_off(d.sb).unwrap();
        },
        (Side::B, CH_CONTROL, crate::hmode::sec::CTRL_ENC_OFF),
    )
    .await;
}

#[tokio::test(start_paused = true)]
async fn disputed_during_file_transfer_pauses() {
    file_pauses_until_confirm(
        |d, a, b| {
            // A's Nutzer stuft B's Schlüssel herab: A sendet ENC_OFF und sperrt.
            a.store
                .with(|s| s.key_set_status("OE5DXL", &b.public(), TrustStatus::Replaced))
                .unwrap();
            d.a.hm_peer_trust_changed("OE5DXL").unwrap();
        },
        (Side::A, CH_CONTROL, crate::hmode::sec::CTRL_ENC_OFF),
    )
    .await;
}

/// M6: Eine neue Anfrage löscht den laufenden Wettlauf nicht – späte
/// SEC-Blöcke unter dem aufgegebenen Schlüssel werden weiter verworfen (nicht
/// als nicht lesbar gezählt). Solange ein verspätetes ENC_ACK noch unterwegs
/// sein kann, ist keine neue Anfrage möglich.
#[tokio::test(start_paused = true)]
async fn new_request_keeps_race() {
    let (a, b) = (Sta::new(), Sta::new());
    let key = [5u8; 32];
    let gid = a.store.add_group("Notfunk", &key);
    b.store.add_group("Notfunk", &key);
    let mut d = enc_duo(&a, &b, true, true, false);
    d.a.hm_enc_request(d.sa, None).unwrap();
    d.pump();
    d.b.hm_enc_answer(d.sb, true).unwrap();
    d.b.send_user(
        d.sb, "spaet
",
    )
    .unwrap();
    let wait = offer_ms(d.a.sessions[&d.sa].link.params());
    tokio::time::advance(std::time::Duration::from_millis(ENC_ANSWER_MS + wait + 1)).await;
    d.a.tick();
    // Gleich danach: noch in der Abwicklung.
    assert_eq!(
        d.a.hm_enc_request(d.sa, Some(gid)),
        Err(super::enc::MSG_ENC_SETTLING.to_string())
    );
    tokio::time::advance(std::time::Duration::from_millis(wait + 1)).await;
    d.a.tick();
    d.a.hm_enc_request(d.sa, Some(gid)).unwrap();
    d.pump();
    let ea = d.events(Side::A);
    let notes = notes_of(&ea);
    assert!(notes.contains(&HamtermNote::SecDiscarded), "{notes:?}");
    assert!(!notes.contains(&HamtermNote::SecUnreadable), "{notes:?}");
    assert!(data_of(&ea).is_empty());
    assert_eq!(sec_now(&mut d, Side::A).tag_failures, 0);
}
