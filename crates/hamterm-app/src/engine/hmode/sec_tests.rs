//! Tests des hamterm-Modus ab Version 3 (Handshake, Prüfzeichen,
//! Vertrauen, Hinweise) mit zwei Engines ohne Netz (`duo`).

use hamterm_ax25::{Frame, LinkParams};

use super::duo::{
    chat_of, duo_prep2, duo_v3, duo_v3_filtered, hamterm_infos, has_debug, notes_of, Duo, Side, Sta,
};
use super::{HState, HamtermInfo, HamtermNote, HamtermState, TrustLevel, MSG_MODE_WAIT};
use super::{WHY_AUTH_TIMEOUT, WHY_BYE_UNVERIFIED, WHY_DATA_MISSING};
use crate::engine::{CommandReply, Event, TransferDirection, TransferProtocol, TransferState};
use crate::hmode::frame::{self, Block, BlockDecoder, Piece, CH_CHAT, CH_CONTROL};
use crate::hmode::sec::{
    check_code, fingerprint_text, sign_keychange, StationKey, AUTH_FAILED, CTRL_CONFIRM,
    CTRL_HELLO, TAG_LEN,
};
use crate::store::TrustStatus;

fn state(d: &Duo, side: Side) -> HamtermState {
    let e = match side {
        Side::A => &d.a,
        Side::B => &d.b,
    };
    match e.sessions[&d.sid(side)].hmode {
        HState::Off => HamtermState::Off,
        HState::Offered { .. } => HamtermState::Offered,
        HState::Active(_) => HamtermState::Active,
    }
}

fn last_info(ev: &[Event]) -> HamtermInfo {
    hamterm_infos(ev).pop().expect("Hamterm-Ereignis")
}

/// Blöcke (und Text) eines I-Frame-Infos.
fn pieces(info: &[u8]) -> Vec<Piece> {
    let mut dec = BlockDecoder::new();
    let mut v = dec.push(info, 0);
    v.extend(dec.flush());
    v
}

fn has_block(info: &[u8], channel: u8, kind: u8) -> bool {
    pieces(info)
        .iter()
        .any(|p| matches!(p, Piece::Block(b) if b.channel == channel && b.kind == kind))
}

/// Ändert im Info-Feld den ersten Block `channel`/`kind` mit `f` (CRC neu).
fn tamper(info: &mut Vec<u8>, channel: u8, kind: u8, f: &mut dyn FnMut(&mut Vec<u8>)) -> bool {
    let mut done = false;
    let mut out = Vec::new();
    for p in pieces(info) {
        match p {
            Piece::Text(t) => out.extend(t),
            Piece::Block(mut b) => {
                if !done && b.channel == channel && b.kind == kind {
                    f(&mut b.payload);
                    done = true;
                }
                out.extend(frame::encode(&b).unwrap());
            }
        }
    }
    *info = out;
    done
}

/// Filter: ersetzt das erste I-Frame von `side` mit Block `channel`/`kind`
/// durch `with` (Text, kein Block).
fn replace_first(
    side: Side,
    channel: u8,
    kind: u8,
    with: &'static [u8],
) -> impl FnMut(Side, &mut Frame) -> bool {
    let mut done = false;
    move |s, f| {
        if !done && s == side && has_block(&f.info, channel, kind) {
            done = true;
            f.info = with.to_vec();
        }
        true
    }
}

fn i_frames(d: &Duo, side: Side, from: usize) -> Vec<Vec<u8>> {
    d.iframes_from(side, from)
}

// --- Handshake, Prüfzeichen, Vertrauen -----------------------------------

/// Nutzerentscheidung im Vertrauensspeicher + `PeerTrustChanged`: die
/// Sitzung meldet die neue Stufe und behält sie bei späteren Zählermeldungen;
/// ein anderes Rufzeichen bleibt unberührt.
#[tokio::test(start_paused = true)]
async fn trust_change_command_updates_session_and_sticks() {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = duo_v3(&a, &b);
    let first = last_info(&d.events(Side::A)).security.unwrap();
    assert_eq!(first.trust, TrustLevel::Unconfirmed);
    assert_eq!(first.peer_pubkey.len(), 64);
    // Anderes Rufzeichen: keine Meldung.
    d.a.hm_peer_trust_changed("OE9XXX").unwrap();
    assert!(hamterm_infos(&d.events(Side::A)).is_empty());
    // Nutzer bestätigt.
    a.store
        .with(|s| s.key_set_status("OE5DXL", &b.public(), TrustStatus::Confirmed))
        .unwrap();
    d.a.hm_peer_trust_changed("oe5dxl").unwrap();
    let ev = hamterm_infos(&d.events(Side::A));
    assert_eq!(ev.len(), 1);
    assert_eq!(
        ev[0].security.as_ref().unwrap().trust,
        TrustLevel::Confirmed
    );
    // Unverändert: keine zweite Meldung.
    d.a.hm_peer_trust_changed("OE5DXL").unwrap();
    assert!(hamterm_infos(&d.events(Side::A)).is_empty());
    // Spätere Zählermeldung trägt weiter „bestätigt“.
    d.a.send_user(
        d.sa, "Hallo
",
    )
    .unwrap();
    d.pump();
    d.run_for(2000).await;
    let infos = hamterm_infos(&d.events(Side::A));
    assert!(!infos.is_empty());
    assert!(infos
        .iter()
        .all(|i| i.security.as_ref().unwrap().trust == TrustLevel::Confirmed));
    // Zurück auf strittig (z. B. „Ersetzen“ eines anderen Schlüssels): Warnung.
    a.store
        .with(|s| s.key_set_status("OE5DXL", &b.public(), TrustStatus::Replaced))
        .unwrap();
    d.a.hm_peer_trust_changed("OE5DXL").unwrap();
    let ev = hamterm_infos(&d.events(Side::A));
    assert_eq!(ev[0].security.as_ref().unwrap().trust, TrustLevel::Disputed);
}

#[tokio::test(start_paused = true)]
async fn v3_handshake_and_tags() {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = duo_v3(&a, &b);
    assert_eq!(state(&d, Side::A), HamtermState::Active);
    assert_eq!(state(&d, Side::B), HamtermState::Active);
    let ea = d.events(Side::A);
    let eb = d.events(Side::B);
    // A: erst „Authentisierung läuft“, dann authentisiert.
    let infos = hamterm_infos(&ea);
    assert!(infos
        .iter()
        .any(|i| i.authenticating && i.security.is_none()));
    let ia = infos.last().unwrap();
    assert_eq!(ia.protocol, 3);
    assert!(!ia.authenticating);
    let sa = ia.security.clone().expect("A: Sicherheit");
    let sb = last_info(&eb).security.expect("B: Sicherheit");
    assert_eq!(sa.peer_call, "OE5DXL");
    assert_eq!(sb.peer_call, "OE2WAO");
    assert_eq!(sa.peer_fingerprint, fingerprint_text(&b.public()));
    assert_eq!(sb.peer_fingerprint, fingerprint_text(&a.public()));
    // Erster Kontakt: unbestätigt, neu gespeichert; Prüfcode auf beiden Seiten gleich.
    assert_eq!(
        (sa.trust, sb.trust),
        (TrustLevel::Unconfirmed, TrustLevel::Unconfirmed)
    );
    assert!(sa.new_key && sb.new_key && !sa.keychange && !sa.other_keys);
    assert_eq!(sa.check_code, sb.check_code);
    assert_eq!(sa.check_code, check_code(&a.public(), &b.public()));
    assert_eq!((sa.tag_failures, sb.tag_failures), (0, 0));
    assert!(notes_of(&ea).is_empty() && notes_of(&eb).is_empty());
    // Vertrauensspeicher je erklärtem Rufzeichen.
    let kb = a.store.with(|s| s.key_lookup("OE5DXL").unwrap());
    assert_eq!(kb.len(), 1);
    assert_eq!(kb[0].pubkey, b.public());
    assert_eq!(kb[0].status, TrustStatus::Unconfirmed);

    // Chat in beiden Richtungen: Blöcke tragen 8 Byte Prüfzeichen, kommen bestätigt an.
    let from = d.log.len();
    d.a.send_user(d.sa, "Hallo Welt, hier ist A.\n").unwrap();
    d.b.send_user(d.sb, "Q\n").unwrap();
    d.pump();
    let fa = i_frames(&d, Side::A, from);
    let fb = i_frames(&d, Side::B, from);
    assert_eq!(fb.len(), 1);
    // CHAT/0 „Q\r“: Nutzdaten = 2 Byte Text + 8 Byte Prüfzeichen.
    assert_eq!(
        frame::describe(&fb[0]).as_deref(),
        Some("hamterm CHAT/0 10 B")
    );
    assert!(fa.iter().all(|f| frame::describe(f).is_some()));
    assert_eq!(
        chat_of(&d.events(Side::B)),
        vec![("Hallo Welt, hier ist A.\n".to_string(), false)]
    );
    assert_eq!(
        chat_of(&d.events(Side::A)),
        vec![("Q\n".to_string(), false)]
    );

    // Zweite Verbindung (neuer Handshake, neue Sitzung): Schlüssel bekannt.
    drop(d);
    let mut d = duo_v3(&a, &b);
    let sa = last_info(&d.events(Side::A)).security.unwrap();
    assert_eq!(sa.trust, TrustLevel::Unconfirmed);
    assert!(!sa.new_key && !sa.other_keys);
    // Bestätigt der Nutzer (Prüfcode verglichen), gilt das beim nächsten Mal.
    a.store
        .with(|s| s.key_set_status("OE5DXL", &b.public(), TrustStatus::Confirmed))
        .unwrap();
    drop(d);
    let mut d = duo_v3(&a, &b);
    let sa = last_info(&d.events(Side::A)).security.unwrap();
    assert_eq!(sa.trust, TrustLevel::Confirmed);
}

#[tokio::test(start_paused = true)]
async fn budget_v3_first_contact_and_known() {
    // Erster Kontakt und bekannter Schlüssel: gleiche Bytes (9.3 Budget).
    let (a, b) = (Sta::new(), Sta::new());
    for round in 0..2 {
        let d = duo_v3(&a, &b);
        let offer = d
            .log
            .iter()
            .position(|(s, f)| *s == Side::A && f.info.starts_with(b"[hamterm:mode? 3]"))
            .expect("Angebot");
        let fa = i_frames(&d, Side::A, offer);
        let fb = i_frames(&d, Side::B, offer);
        let la: Vec<usize> = fa.iter().map(Vec::len).collect();
        let lb: Vec<usize> = fb.iter().map(Vec::len).collect();
        // A→B: Angebotszeile 18 + HELLO_A 149; B→A: Annahme 17 + HELLO_B 149, CONFIRM 14.
        assert_eq!(la, vec![18, 149], "Runde {round}");
        assert_eq!(lb, vec![166, 14], "Runde {round}");
        assert!(la.iter().sum::<usize>() <= 400 && lb.iter().sum::<usize>() <= 400);
        assert_eq!(
            frame::describe(&fa[1]).as_deref(),
            Some("hamterm CTRL/1 HELLO 143 B")
        );
        assert!(fb[0].starts_with(b"[hamterm:mode 3]\r"));
        assert_eq!(
            frame::describe(&fb[1]).as_deref(),
            Some("hamterm CTRL/6 CONFIRM 8 B")
        );
    }
}

#[tokio::test(start_paused = true)]
async fn budget_v3_with_keychange_and_keychange_accepted_silently() {
    let (a, b) = (Sta::new(), Sta::new());
    drop(duo_v3(&a, &b));
    // A bestätigt B; B wechselt danach den Schlüssel mit Nachweis.
    a.store
        .with(|s| s.key_set_status("OE5DXL", &b.public(), TrustStatus::Confirmed))
        .unwrap();
    let new = StationKey::generate();
    let kc = sign_keychange(&b.key, "OE5DXL", &new.public()).unwrap();
    let b2 = Sta {
        key: new,
        kc: Some(kc),
        store: b.store.clone(),
    };
    let mut d = duo_v3(&a, &b2);
    let offer = d
        .log
        .iter()
        .position(|(s, f)| *s == Side::A && f.info.starts_with(b"[hamterm:mode? 3]"))
        .unwrap();
    let lb: Vec<usize> = i_frames(&d, Side::B, offer).iter().map(Vec::len).collect();
    // Paket 1 mit KEYCHANGE: 17 + 221 = 238 ≤ 256; gesamt 252 ≤ 600.
    assert_eq!(lb, vec![238, 14]);
    let ea = d.events(Side::A);
    let sa = last_info(&ea).security.unwrap();
    // Ohne Warnung übernommen: Status des alten Schlüssels, alter „ersetzt“.
    assert_eq!(sa.trust, TrustLevel::Confirmed);
    assert!(sa.keychange);
    assert!(!hamterm_infos(&ea).iter().any(|i| i
        .security
        .as_ref()
        .is_some_and(|s| s.trust == TrustLevel::Disputed)));
    let keys = a.store.with(|s| s.key_lookup("OE5DXL").unwrap());
    let st = |pk: [u8; 32]| keys.iter().find(|k| k.pubkey == pk).map(|k| k.status);
    assert_eq!(st(b.public()), Some(TrustStatus::Replaced));
    assert_eq!(st(b2.public()), Some(TrustStatus::Confirmed));
}

#[tokio::test(start_paused = true)]
async fn new_key_for_known_call_disputed() {
    let (a, b) = (Sta::new(), Sta::new());
    drop(duo_v3(&a, &b));
    // Zweiter Rechner bzw. Neuinstallation: gleiches Rufzeichen, anderer Schlüssel.
    let b2 = Sta {
        key: StationKey::generate(),
        kc: None,
        store: Sta::new().store,
    };
    let mut d = duo_v3(&a, &b2);
    let sa = last_info(&d.events(Side::A)).security.unwrap();
    assert_eq!(
        sa.trust,
        TrustLevel::Disputed,
        "Warnung, keine stille Übernahme"
    );
    assert!(sa.new_key && sa.other_keys);
    assert_eq!(sa.peer_fingerprint, fingerprint_text(&b2.public()));
    // Der alte Schlüssel bleibt, wie er war.
    let keys = a.store.with(|s| s.key_lookup("OE5DXL").unwrap());
    assert_eq!(keys.len(), 2);
    assert_eq!(
        keys.iter().find(|k| k.pubkey == b.public()).unwrap().status,
        TrustStatus::Unconfirmed
    );
    // Ein ungültiger Nachweis (falscher alter Schlüssel) ändert daran nichts.
    let new = StationKey::generate();
    let kc = sign_keychange(&StationKey::generate(), "OE5DXL", &new.public()).unwrap();
    let b3 = Sta {
        key: new,
        kc: Some(kc),
        store: Sta::new().store,
    };
    let mut d = duo_v3(&a, &b3);
    let sa = last_info(&d.events(Side::A)).security.unwrap();
    assert_eq!(sa.trust, TrustLevel::Disputed);
    assert!(!sa.keychange);
    assert_eq!(state(&d, Side::A), HamtermState::Active, "kein Abbruch");
}

#[tokio::test(start_paused = true)]
async fn chat_40_chars_not_larger_than_plain() {
    // Budget: 40 Zeichen + Zeilenende im Modus mit Signatur (Block samt
    // Verwaltung und Prüfzeichen) nicht größer als im Klartext (41 Byte).
    let lines = [
        "Hallo Mike, wie geht es dir heute? 73 de",
        "Danke fuer die Verbindung, bis bald! 73!",
        "Good morning, signal is fine here. 73 de",
    ];
    for line in lines {
        assert_eq!(line.len(), 40);
        let (a, b) = (Sta::new(), Sta::new());
        let mut d = duo_v3(&a, &b);
        let from = d.log.len();
        d.a.send_user(d.sa, &format!("{line}\n")).unwrap();
        d.pump();
        let f = i_frames(&d, Side::A, from);
        assert_eq!(f.len(), 1);
        assert!(f[0].len() <= 41, "{line:?}: {} Byte", f[0].len());
        assert_eq!(
            chat_of(&d.events(Side::B)),
            vec![(format!("{line}\n"), false)]
        );
    }
}

#[tokio::test(start_paused = true)]
async fn v2_peer_no_security() {
    let (a, b) = (Sta::new(), Sta::new());
    // B wie eine 5b-Station (Version 2), A unbekannt für B und umgekehrt.
    let mut d = duo_prep2(
        |_| {},
        |_| {},
        |_, _| true,
        LinkParams::default(),
        |e| a.apply(e),
        |e| {
            b.apply(e);
            e.mode_version = 2;
        },
    );
    let ea = d.events(Side::A);
    let ia = last_info(&ea);
    assert_eq!((ia.state, ia.protocol), (HamtermState::Active, 2));
    assert!(ia.security.is_none() && !ia.authenticating && !ia.no_signature);
    assert!(
        notes_of(&ea).is_empty(),
        "unbekannte Gegenstelle: kein Hinweis"
    );
    assert!(!d
        .log
        .iter()
        .any(|(_, f)| has_block(&f.info, CH_CONTROL, CTRL_HELLO)));
    // Chat wie in 5b: ohne Prüfzeichen, nicht markiert.
    let from = d.log.len();
    d.b.send_user(d.sb, "Q\n").unwrap();
    d.pump();
    assert_eq!(
        frame::describe(&i_frames(&d, Side::B, from)[0]).as_deref(),
        Some("hamterm CHAT/0 2 B")
    );
    assert_eq!(
        chat_of(&d.events(Side::A)),
        vec![("Q\n".to_string(), false)]
    );
    assert!(a.store.with(|s| s.key_lookup("OE5DXL").unwrap()).is_empty());
}

#[tokio::test(start_paused = true)]
async fn without_station_key_at_most_v2() {
    // Tresor gesperrt bzw. kein Schlüssel: höchstens Version 2 (anbietend und annehmend).
    let (a, b) = (Sta::new(), Sta::new());
    let d = duo_prep2(
        |_| {},
        |_| {},
        |_, _| true,
        LinkParams::default(),
        |e| {
            a.apply(e);
            e.credentials = None;
        },
        |e| b.apply(e),
    );
    assert!(d
        .log
        .iter()
        .any(|(s, f)| *s == Side::A && f.info.starts_with(b"[hamterm:mode? 2]")));
    assert!(d
        .log
        .iter()
        .any(|(s, f)| *s == Side::B && f.info.starts_with(b"[hamterm:mode 2]")));
    let d = duo_prep2(
        |_| {},
        |_| {},
        |_, _| true,
        LinkParams::default(),
        |e| a.apply(e),
        |e| {
            b.apply(e);
            e.credentials = Some(Box::new(super::duo::KeyCreds(None)));
        },
    );
    assert!(d
        .log
        .iter()
        .any(|(s, f)| *s == Side::A && f.info.starts_with(b"[hamterm:mode? 3]")));
    assert!(d
        .log
        .iter()
        .any(|(s, f)| *s == Side::B && f.info == b"[hamterm:mode 2]\r"));
    assert_eq!(state(&d, Side::A), HamtermState::Active);
}

// --- Angriffe und Fehler im Handshake --------------------------------------

#[tokio::test(start_paused = true)]
async fn forged_hello_ends_mode() {
    let (a, b) = (Sta::new(), Sta::new());
    // Signatur in HELLO_B verfälscht (CRC neu berechnet).
    let mut d = duo_v3_filtered(&a, &b, |side, f| {
        if side == Side::B {
            tamper(&mut f.info, CH_CONTROL, CTRL_HELLO, &mut |p| {
                let n = p.len();
                p[n - 1] ^= 0x01;
            });
        }
        true
    });
    assert_eq!(state(&d, Side::A), HamtermState::Off);
    assert_eq!(state(&d, Side::B), HamtermState::Off);
    let ea = d.events(Side::A);
    let ia = last_info(&ea);
    assert_eq!(ia.reason.as_deref(), Some(AUTH_FAILED));
    assert!(ia.security.is_none());
    assert!(
        hamterm_infos(&ea).iter().all(|i| i.security.is_none()),
        "nie „echt“"
    );
    // A sendet ein BYE ohne Prüfzeichen; die Verbindung bleibt als Terminal.
    assert!(d
        .log
        .iter()
        .any(|(s, f)| *s == Side::A
            && frame::describe(&f.info).as_deref() == Some("hamterm CTRL/0 0 B")));
    assert_eq!(
        last_info(&d.events(Side::B)).reason.as_deref(),
        Some("Gegenstelle hat den hamterm-Modus beendet")
    );
    assert!(a.store.with(|s| s.key_lookup("OE5DXL").unwrap()).is_empty());
    let from = d.log.len();
    d.a.send_user(d.sa, "weiter im Terminal\n").unwrap();
    d.pump();
    assert_eq!(
        i_frames(&d, Side::A, from),
        vec![b"weiter im Terminal\r".to_vec()]
    );

    // HELLO_A verfälscht (getauschtes eph): B bricht ab, A geht mit dem BYE aus.
    let mut d = duo_v3_filtered(&a, &b, |side, f| {
        if side == Side::A {
            tamper(&mut f.info, CH_CONTROL, CTRL_HELLO, &mut |p| p[20] ^= 0x40);
        }
        true
    });
    assert_eq!(state(&d, Side::A), HamtermState::Off);
    assert_eq!(state(&d, Side::B), HamtermState::Off);
    assert_eq!(
        last_info(&d.events(Side::B)).reason.as_deref(),
        Some(AUTH_FAILED)
    );
    assert!(b.store.with(|s| s.key_lookup("OE2WAO").unwrap()).is_empty());
    assert!(hamterm_infos(&d.events(Side::A))
        .iter()
        .all(|i| i.security.is_none()));
}

#[tokio::test(start_paused = true)]
async fn forged_confirm_ends_mode() {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = duo_v3_filtered(&a, &b, |side, f| {
        if side == Side::B {
            tamper(&mut f.info, CH_CONTROL, CTRL_CONFIRM, &mut |p| p[0] ^= 0x01);
        }
        true
    });
    // A: kein gültiges CONFIRM → Abbruch, BYE ohne Prüfzeichen, kein Vertrauenseintrag.
    let ea = d.events(Side::A);
    assert_eq!(last_info(&ea).reason.as_deref(), Some(AUTH_FAILED));
    assert!(hamterm_infos(&ea).iter().all(|i| i.security.is_none()));
    assert!(a.store.with(|s| s.key_lookup("OE5DXL").unwrap()).is_empty());
    // B war schon fertig: das BYE ohne Prüfzeichen beendet trotzdem (sicherer Ausfall).
    let eb = d.events(Side::B);
    assert_eq!(state(&d, Side::B), HamtermState::Off);
    assert_eq!(last_info(&eb).reason.as_deref(), Some(WHY_BYE_UNVERIFIED));
    assert_eq!(notes_of(&eb), vec![HamtermNote::EndedUnverified]);

    // Erster Block nach HELLO_B ist kein CONFIRM (hier ein Chat-Block): Abbruch.
    let chat = frame::encode(&Block {
        channel: CH_CHAT,
        kind: 0,
        payload: b"Hallo12345678".to_vec(),
    })
    .unwrap();
    let mut done = false;
    let mut d = duo_v3_filtered(&a, &b, move |side, f| {
        if !done && side == Side::B && has_block(&f.info, CH_CONTROL, CTRL_CONFIRM) {
            done = true;
            f.info = chat.clone();
        }
        true
    });
    let ea = d.events(Side::A);
    assert_eq!(state(&d, Side::A), HamtermState::Off);
    assert_eq!(last_info(&ea).reason.as_deref(), Some(AUTH_FAILED));
    assert!(
        !chat_of(&ea).iter().any(|(t, _)| t.contains("Hallo")),
        "nichts angezeigt: {:?}",
        chat_of(&ea)
    );
}

#[tokio::test(start_paused = true)]
async fn handshake_survives_a_long_radio_gap() {
    // Kurze Fristen wie bei 9600 Baud. Ab HELLO_A geht nichts mehr durch.
    let link = LinkParams {
        t1_init_ms: 2_000,
        t1_max_ms: 10_000,
        ..LinkParams::default()
    };
    let wait = super::offer_ms(&link);
    let (a, b) = (Sta::new(), Sta::new());
    let mut gap = false;
    let mut d = duo_prep2(
        |_| {},
        |_| {},
        move |side, f| {
            gap |= side == Side::A && has_block(&f.info, CH_CONTROL, CTRL_HELLO);
            !gap
        },
        link,
        |e| a.apply(e),
        |e| b.apply(e),
    );
    // Beide Seiten warten länger als die Frist, der Link wiederholt noch.
    let until = d.a.now_ms() + wait + 5_000;
    while d.a.now_ms() < until {
        d.run_dropping(500).await;
    }
    assert_eq!(state(&d, Side::A), HamtermState::Active);
    assert_eq!(state(&d, Side::B), HamtermState::Active);
    // Der Weg geht wieder: Die Prüfung wird fertig.
    d.run_for(30_000).await;
    for side in [Side::A, Side::B] {
        let i = last_info(&d.events(side));
        assert!(i.security.is_some() && !i.authenticating, "{side:?}: {i:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn handshake_times_out_without_answer() {
    let wait = super::offer_ms(&LinkParams::default());
    // HELLO_A kommt nie an (durch Text ersetzt): B gibt nach der Frist auf.
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = duo_v3_filtered(
        &a,
        &b,
        replace_first(Side::A, CH_CONTROL, CTRL_HELLO, b"x\r"),
    );
    assert_eq!(state(&d, Side::B), HamtermState::Active);
    assert!(last_info(&d.events(Side::B)).authenticating);
    d.run_for(wait + 1).await;
    assert_eq!(state(&d, Side::A), HamtermState::Off);
    assert_eq!(state(&d, Side::B), HamtermState::Off);
    assert_eq!(
        last_info(&d.events(Side::B)).reason.as_deref(),
        Some(WHY_AUTH_TIMEOUT)
    );

    // CONFIRM kommt nie an: A gibt auf; B (fertig) endet mit dem BYE ohne Prüfzeichen.
    let mut d = duo_v3_filtered(
        &a,
        &b,
        replace_first(Side::B, CH_CONTROL, CTRL_CONFIRM, b"y\r"),
    );
    assert!(last_info(&d.events(Side::A)).authenticating);
    // Eine Eingabe wartet; nach dem Abbruch geht sie als Terminaltext hinaus.
    let sid = match d.a.send_user(d.sa, "frueh\n") {
        Ok(CommandReply::Sent(n)) => n,
        r => panic!("{r:?}"),
    };
    d.run_for(wait - 1).await;
    assert_eq!(state(&d, Side::A), HamtermState::Active);
    d.run_for(2).await;
    let ea = d.events(Side::A);
    assert_eq!(last_info(&ea).reason.as_deref(), Some(WHY_AUTH_TIMEOUT));
    assert!(hamterm_infos(&ea).iter().all(|i| i.security.is_none()));
    d.run_for(5_000).await;
    let ea = d.events(Side::A);
    assert!(ea
        .iter()
        .any(|e| matches!(e, Event::Delivered { send, .. } if *send == sid)));
    assert_eq!(state(&d, Side::B), HamtermState::Off);
    let eb = d.events(Side::B);
    assert_eq!(notes_of(&eb), vec![HamtermNote::EndedUnverified]);
    assert!(
        chat_of(&eb).contains(&("frueh\n".to_string(), false)),
        "{:?}",
        chat_of(&eb)
    );

    // Annahme mit 3, aber ohne HELLO_B: A wartet höchstens die Frist.
    let mut d = duo_v3_filtered(&a, &b, |side, f| {
        if side == Side::B && f.info.starts_with(b"[hamterm:mode 3]") {
            f.info = b"[hamterm:mode 3]\r".to_vec();
        }
        true
    });
    assert!(last_info(&d.events(Side::A)).authenticating);
    d.run_for(wait + 1).await;
    assert_eq!(state(&d, Side::A), HamtermState::Off);
    let ea = d.events(Side::A);
    assert!(hamterm_infos(&ea).iter().all(|i| i.security.is_none()));
}

#[tokio::test(start_paused = true)]
async fn input_waits_for_handshake() {
    let (a, b) = (Sta::new(), Sta::new());
    // Erste Aussendung des CONFIRM verlieren: A wartet bis zur Wiederholung (T1).
    let mut lost = false;
    let mut d = duo_v3_filtered(&a, &b, move |side, f| {
        if side == Side::B && !lost && has_block(&f.info, CH_CONTROL, CTRL_CONFIRM) {
            lost = true;
            return false;
        }
        true
    });
    assert!(last_info(&d.events(Side::A)).authenticating);
    let from = d.log.len();
    let sid = match d.a.send_user(d.sa, "frueh getippt\n") {
        Ok(CommandReply::Sent(n)) => n,
        r => panic!("{r:?}"),
    };
    let path = d.dir.path().join("t.bin");
    std::fs::write(&path, b"x").unwrap();
    assert_eq!(
        d.a.send_file(
            d.sa,
            &path,
            crate::engine::TxCompression::None,
            TransferProtocol::Hamterm
        ),
        Err(MSG_MODE_WAIT.to_string())
    );
    d.pump();
    assert!(
        i_frames(&d, Side::A, from).is_empty(),
        "nichts vor dem Abschluss"
    );
    d.run_for(10_000).await;
    let ea = d.events(Side::A);
    assert!(last_info(&ea).security.is_some());
    // Danach mit Prüfzeichen gesendet; `Delivered` mit der gemeldeten Id.
    assert_eq!(
        chat_of(&d.events(Side::B)),
        vec![("frueh getippt\n".to_string(), false)]
    );
    assert!(ea
        .iter()
        .any(|e| matches!(e, Event::Delivered { send, .. } if *send == sid)));
}

// --- Prüfzeichen im laufenden Modus ----------------------------------------

#[tokio::test(start_paused = true)]
async fn tampered_chat_marked_unverified() {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = duo_v3(&a, &b);
    d.events(Side::B);
    // Ein Byte im Text eines CHAT/0 gekippt, CRC neu: Text markiert, Zähler +1.
    d.a.send_user(d.sa, "Q\n").unwrap();
    d.pump_with(|side, f| {
        if side == Side::A {
            tamper(&mut f.info, CH_CHAT, 0, &mut |p| p[0] = b'R');
        }
        true
    });
    assert_eq!(chat_of(&d.events(Side::B)), vec![("R\n".to_string(), true)]);
    // Der verfälschte Block hatte einen echten Zählerwert verbraucht: Der
    // nächste echte Block zeigt die Lücke (ohne weiteren Zuschlag).
    d.a.send_user(d.sa, "Q\n").unwrap();
    d.run_for(1_500).await;
    let eb = d.events(Side::B);
    assert_eq!(chat_of(&eb), vec![("Q\n".to_string(), false)]);
    assert_eq!(notes_of(&eb), vec![HamtermNote::BlocksMissing { count: 1 }]);
    assert_eq!(last_info(&eb).security.unwrap().tag_failures, 1);
    assert_eq!(state(&d, Side::B), HamtermState::Active);
    // Gepackter Chat mit falschem Prüfzeichen: probeweise entpackt, markiert.
    let long = "Hallo Mike, wie geht es dir heute? 73 de\n";
    d.a.send_user(d.sa, long).unwrap();
    d.pump_with(|side, f| {
        if side == Side::A {
            tamper(&mut f.info, CH_CHAT, 1, &mut |p| {
                let n = p.len();
                p[n - 1] ^= 0x80;
            });
        }
        true
    });
    let eb = d.events(Side::B);
    assert_eq!(chat_of(&eb), vec![(long.to_string(), true)]);
    assert!(notes_of(&eb).is_empty());
    // Der Sender hat ihn in seinen Verlauf genommen, der Empfänger nicht: Die
    // Lücke sperrt den Entpacker, der nächste CHAT/1 ohne RESET beendet den
    // Modus, statt Text aus einem abweichenden Verlauf als echt zu zeigen.
    d.a.send_user(d.sa, "Hallo Mike, wie geht es dir morgen? 73 de\n")
        .unwrap();
    d.run_for(1_500).await;
    let eb = d.events(Side::B);
    assert!(chat_of(&eb).iter().all(|(_, v)| *v), "{:?}", chat_of(&eb));
    assert_eq!(notes_of(&eb), vec![HamtermNote::BlocksMissing { count: 1 }]);
    assert_eq!(state(&d, Side::B), HamtermState::Off);
    assert_eq!(last_info(&eb).reason.as_deref(), Some("Kompressionsfehler"));
}

#[tokio::test(start_paused = true)]
async fn replayed_and_injected_blocks_rejected() {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = duo_v3(&a, &b);
    let from = d.log.len();
    d.a.send_user(d.sa, "Q\n").unwrap();
    d.pump();
    let recorded = i_frames(&d, Side::A, from).remove(0);
    d.events(Side::B);
    // Wiederholung (aufgezeichneter Block): nie als echt.
    d.a.send_raw(d.sa, &recorded).unwrap();
    d.pump();
    assert_eq!(chat_of(&d.events(Side::B)), vec![("Q\n".to_string(), true)]);
    // HELLO nach dem Handshake und ENC_REQ ohne Prüfzeichen: verworfen.
    let hello = d
        .log
        .iter()
        .find(|(s, f)| *s == Side::A && has_block(&f.info, CH_CONTROL, CTRL_HELLO))
        .map(|(_, f)| f.info.clone())
        .unwrap();
    d.a.send_raw(d.sa, &hello).unwrap();
    let enc_req = frame::encode(&Block {
        channel: CH_CONTROL,
        kind: 2,
        payload: vec![1; 9],
    })
    .unwrap();
    d.a.send_raw(d.sa, &enc_req).unwrap();
    // SEC-Block (Verschlüsselung nicht vereinbart): nicht lesbar, nie Text.
    let sec = frame::encode(&Block {
        channel: 3,
        kind: 1,
        payload: vec![7; 30],
    })
    .unwrap();
    d.a.send_raw(d.sa, &sec).unwrap();
    d.run_for(1_500).await;
    let eb = d.events(Side::B);
    assert!(chat_of(&eb).is_empty(), "{:?}", chat_of(&eb));
    assert!(has_debug(&eb, "Steuerblock Art 1"));
    assert!(has_debug(&eb, "Steuerblock Art 2"));
    assert_eq!(notes_of(&eb), vec![HamtermNote::SecUnreadable]);
    assert_eq!(last_info(&eb).security.unwrap().tag_failures, 4);
    // Echte Blöcke danach: ohne Lücke, ohne Zuschlag.
    d.a.send_user(d.sa, "echt\n").unwrap();
    d.run_for(1_500).await;
    let eb = d.events(Side::B);
    assert_eq!(chat_of(&eb), vec![("echt\n".to_string(), false)]);
    assert!(notes_of(&eb).is_empty());
    assert_eq!(state(&d, Side::B), HamtermState::Active);
}

#[tokio::test(start_paused = true)]
async fn text_outside_blocks_marked_in_v3() {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = duo_v3(&a, &b);
    d.events(Side::A);
    d.b.send_raw(d.sb, b"Knotentext\r").unwrap();
    d.pump();
    assert_eq!(
        chat_of(&d.events(Side::A)),
        vec![("Knotentext\n".to_string(), true)]
    );
}

#[tokio::test(start_paused = true)]
async fn counter_gap_is_visible_and_locks_unpacker() {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = duo_v3(&a, &b);
    d.events(Side::B);
    // Ein Block fehlt (durch Text ersetzt), der nächste zeigt die Lücke.
    d.a.send_user(d.sa, "eins\n").unwrap();
    d.pump_with(replace_first(Side::A, CH_CHAT, 0, b"zz\r"));
    d.a.send_user(d.sa, "Q\n").unwrap();
    d.run_for(1_500).await;
    let eb = d.events(Side::B);
    assert_eq!(
        chat_of(&eb),
        vec![("zz\n".to_string(), true), ("Q\n".to_string(), false)]
    );
    assert_eq!(notes_of(&eb), vec![HamtermNote::BlocksMissing { count: 1 }]);
    assert_eq!(last_info(&eb).security.unwrap().tag_failures, 1);
    // Fehlt ein gepackter Block (der mit RESET), ist der Verlauf nicht mehr
    // synchron: der nächste bestätigte CHAT/1 ohne RESET beendet den Modus.
    let long = "Hallo Mike, wie geht es dir heute? 73 de\n";
    d.a.send_user(d.sa, long).unwrap();
    d.pump_with(replace_first(Side::A, CH_CHAT, 1, b"zz\r"));
    d.a.send_user(d.sa, long).unwrap();
    d.pump();
    let eb = d.events(Side::B);
    assert!(notes_of(&eb).contains(&HamtermNote::BlocksMissing { count: 1 }));
    assert_eq!(state(&d, Side::B), HamtermState::Off);
    assert_eq!(last_info(&eb).reason.as_deref(), Some("Kompressionsfehler"));
    assert!(
        !chat_of(&eb).iter().any(|(t, v)| t == long && !v),
        "nie falscher Text als echt"
    );
}

#[tokio::test(start_paused = true)]
async fn counter_gap_aborts_file_receive() {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = duo_v3(&a, &b);
    // Nicht packbare Daten, mehrere DATA-Blöcke.
    let mut x: u32 = 7;
    let bytes: Vec<u8> = (0..3000)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 24) as u8
        })
        .collect();
    let path = d.dir.path().join("daten.bin");
    std::fs::write(&path, &bytes).unwrap();
    d.a.send_file(
        d.sa,
        &path,
        crate::engine::TxCompression::None,
        TransferProtocol::Hamterm,
    )
    .unwrap();
    let mut n = 0;
    d.pump_with(move |side, f| {
        if side == Side::A && has_block(&f.info, 2, 3) {
            n += 1;
            if n == 2 {
                f.info = b"zz\r".to_vec();
            }
        }
        true
    });
    d.run_for(30_000).await;
    let eb = d.events(Side::B);
    let rx: Vec<_> = eb
        .iter()
        .filter_map(|e| match e {
            Event::Transfer { transfer, .. } if transfer.direction == TransferDirection::Rx => {
                Some(transfer.clone())
            }
            _ => None,
        })
        .collect();
    let end = rx.last().unwrap();
    assert_eq!(end.state, TransferState::Failed);
    assert_eq!(end.message.as_deref(), Some(WHY_DATA_MISSING));
    assert!(end.resumable, "Teildatei bleibt fortsetzbar");
    assert!(notes_of(&eb).contains(&HamtermNote::BlocksMissing { count: 1 }));
    // Der Sender erfährt es über ABORT_RX.
    let ea = d.events(Side::A);
    let tx = ea
        .iter()
        .rev()
        .find_map(|e| match e {
            Event::Transfer { transfer, .. } if transfer.direction == TransferDirection::Tx => {
                Some(transfer.clone())
            }
            _ => None,
        })
        .unwrap();
    assert_eq!(tx.state, TransferState::Aborted);
    assert_eq!(
        state(&d, Side::B),
        HamtermState::Active,
        "Modus läuft weiter"
    );
}

#[tokio::test(start_paused = true)]
async fn v3_file_transfer_tagged_and_fits_packet() {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = duo_v3(&a, &b);
    let mut x: u32 = 99;
    let bytes: Vec<u8> = (0..5000)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 24) as u8
        })
        .collect();
    let path = d.dir.path().join("bild.bin");
    std::fs::write(&path, &bytes).unwrap();
    let from = d.log.len();
    d.a.send_file(
        d.sa,
        &path,
        crate::engine::TxCompression::None,
        TransferProtocol::Hamterm,
    )
    .unwrap();
    d.run_for(60_000).await;
    let saved = d.dir.path().join("dl-b").join("bild.bin");
    assert_eq!(std::fs::read(&saved).unwrap(), bytes);
    let paclen = LinkParams::default().paclen;
    for f in i_frames(&d, Side::A, from) {
        assert!(f.len() <= paclen, "{} > {paclen}", f.len());
    }
    // DATA: 250 − 8 Byte Inhalt + 8 Byte Prüfzeichen = 250.
    assert!(i_frames(&d, Side::A, from)
        .iter()
        .any(|f| frame::describe(f).as_deref() == Some("hamterm FILE/3 250 B")));
    assert_eq!(
        last_info(&d.events(Side::B)).security.unwrap().tag_failures,
        0
    );
}

#[tokio::test(start_paused = true)]
async fn tail_verifies_chat_crossing_bye() {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = duo_v3(&a, &b);
    d.events(Side::A);
    d.events(Side::B);
    // B schreibt, während A den Modus beendet (BYE mit Prüfzeichen).
    d.b.send_user(d.sb, "noch schnell\n").unwrap();
    d.a.settings.advanced.hamterm_mode = false;
    d.a.hm_mode_switched_off();
    d.pump();
    assert_eq!(
        chat_of(&d.events(Side::A)),
        vec![("noch schnell\n".to_string(), false)]
    );
    let eb = d.events(Side::B);
    assert_eq!(
        last_info(&eb).reason.as_deref(),
        Some("Gegenstelle hat den hamterm-Modus beendet")
    );
    assert!(notes_of(&eb).is_empty(), "BYE bestätigt");
    let bye = d
        .log
        .iter()
        .rev()
        .find(|(s, f)| *s == Side::A && has_block(&f.info, CH_CONTROL, 0))
        .unwrap();
    assert_eq!(
        frame::describe(&bye.1.info).as_deref(),
        Some(format!("hamterm CTRL/0 {TAG_LEN} B").as_str())
    );
}

#[tokio::test(start_paused = true)]
async fn call_mismatch_notes_over_node() {
    let (a, b) = (Sta::new(), Sta::new());
    // A zunächst ohne Modus; B meldet eine Weiterverbindung (Knoten), A sieht OE9XYZ.
    let mut d = duo_prep2(
        |s| s.advanced.hamterm_mode = false,
        |_| {},
        |_, _| true,
        LinkParams::default(),
        |e| a.apply(e),
        |e| b.apply(e),
    );
    d.b.send_raw(d.sb, b"*** connected to OE9XYZ\r").unwrap();
    d.pump();
    d.a.settings.advanced.hamterm_mode = true;
    let sid = format!("{}\r", crate::incoming::sid_line(true));
    d.b.send_raw(d.sb, sid.as_bytes()).unwrap();
    d.pump();
    let ea = d.events(Side::A);
    let eb = d.events(Side::B);
    assert_eq!(state(&d, Side::A), HamtermState::Active);
    assert!(last_info(&ea).security.is_some());
    assert_eq!(
        notes_of(&ea),
        vec![HamtermNote::CallMismatch {
            declared: "OE5DXL".into(),
            seen: "OE9XYZ".into()
        }]
    );
    assert_eq!(
        notes_of(&eb),
        vec![HamtermNote::SeenAs {
            seen: "OE9XYZ".into()
        }]
    );
    // Fremdes Grundrufzeichen: nichts in den Vertrauensspeicher, strittig;
    // `H` gesehen beim gesehenen.
    let sec = last_info(&ea).security.unwrap();
    assert_eq!(sec.trust, TrustLevel::Disputed);
    assert!(sec.call_mismatch);
    assert!(a.store.with(|s| s.key_lookup("OE5DXL").unwrap()).is_empty());
    assert!(a.store.with(|s| s.key_lookup("OE9XYZ").unwrap()).is_empty());
    assert!(a.store.with(|s| s.h_seen("OE9XYZ").unwrap()));
    // Auch ein später bestätigter Schlüssel des genannten Rufzeichens hebt
    // die Verbindung über das fremde Rufzeichen nicht an.
    a.store
        .with(|s| {
            s.key_seen("OE5DXL", &b.public(), 1, None)?;
            s.key_set_status("OE5DXL", &b.public(), TrustStatus::Confirmed)
        })
        .unwrap();
    d.a.hm_peer_trust_changed("OE5DXL").unwrap();
    // Keine Meldung: bleibt strittig.
    assert!(hamterm_infos(&d.events(Side::A)).is_empty());
}

/// Über einen Knoten mit gleichem Grundrufzeichen, anderer SSID: wie direkt
/// (Schlüssel gespeichert, unbestätigt, kein Hinweis).
#[tokio::test(start_paused = true)]
async fn same_base_other_ssid_over_node_trusted() {
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = duo_prep2(
        |s| s.advanced.hamterm_mode = false,
        |_| {},
        |_, _| true,
        LinkParams::default(),
        |e| a.apply(e),
        |e| b.apply(e),
    );
    d.b.send_raw(
        d.sb,
        b"*** connected to OE5DXL-7
",
    )
    .unwrap();
    d.pump();
    d.a.settings.advanced.hamterm_mode = true;
    let sid = format!(
        "{}
",
        crate::incoming::sid_line(true)
    );
    d.b.send_raw(d.sb, sid.as_bytes()).unwrap();
    d.pump();
    let ea = d.events(Side::A);
    assert_eq!(state(&d, Side::A), HamtermState::Active);
    let sec = last_info(&ea).security.unwrap();
    assert_eq!(sec.trust, TrustLevel::Unconfirmed);
    assert!(!sec.call_mismatch);
    assert!(!notes_of(&ea)
        .iter()
        .any(|n| matches!(n, HamtermNote::CallMismatch { .. })));
    assert_eq!(a.store.with(|s| s.key_lookup("OE5DXL").unwrap()).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn downgrade_notice_for_known_peer() {
    let (a, b) = (Sta::new(), Sta::new());
    drop(duo_v3(&a, &b));
    // Bekannte Gegenstelle antwortet nur mit Version 2: sichtbarer Hinweis.
    let mut d = duo_prep2(
        |_| {},
        |_| {},
        |_, _| true,
        LinkParams::default(),
        |e| a.apply(e),
        |e| {
            b.apply(e);
            e.mode_version = 2;
        },
    );
    let ea = d.events(Side::A);
    assert_eq!(notes_of(&ea), vec![HamtermNote::NoSignature]);
    let ia = last_info(&ea);
    assert_eq!(ia.protocol, 2);
    assert!(ia.no_signature && ia.security.is_none());

    // Abfrage per T3 (TimerRecovery und zurück) in derselben Verbindung: kein
    // neuer Hinweis, das Kennzeichen bleibt stehen.
    let t3 = LinkParams::default().t3_ms;
    d.run_for(t3 + 2 * super::offer_ms(&LinkParams::default()) + 1000)
        .await;
    let ea = d.events(Side::A);
    assert!(ea.iter().any(|e| matches!(
        e,
        Event::SessionState {
            state: hamterm_ax25::LinkState::TimerRecovery,
            ..
        }
    )));
    assert!(notes_of(&ea).is_empty());
    assert!(hamterm_infos(&ea).iter().all(|i| i.no_signature));

    // Bekannte Gegenstelle ohne `H` in der Kennzeile: Hinweis nach der Frist.
    let mut d = duo_prep2(
        |_| {},
        |s| s.advanced.hamterm_mode = false,
        |_, _| true,
        LinkParams::default(),
        |e| a.apply(e),
        |e| b.apply(e),
    );
    assert!(notes_of(&d.events(Side::A)).is_empty());
    let wait = 2 * super::offer_ms(&LinkParams::default());
    d.run_for(wait + 1).await;
    let ea = d.events(Side::A);
    assert_eq!(notes_of(&ea), vec![HamtermNote::NoSignature]);
    assert!(last_info(&ea).no_signature);

    // Neuaufbau bzw. erneut erkanntes Ziel (dieselbe Station): keine zweite
    // Systemzeile, das Kennzeichen kommt aber wieder.
    let sid = d.sid(Side::A);
    d.eng(Side::A).target_changed(sid);
    d.run_for(wait + 1).await;
    let ea = d.events(Side::A);
    assert!(notes_of(&ea).is_empty());
    assert!(last_info(&ea).no_signature);

    // Mit Version 3: kein Hinweis.
    let mut d = duo_v3(&a, &b);
    d.run_for(wait + 1).await;
    assert!(notes_of(&d.events(Side::A)).is_empty());
}

#[tokio::test(start_paused = true)]
async fn monitor_reads_signed_packed_chat() {
    // Version 3: Signatur ändert nichts an der Lesbarkeit (Prüfzeichen am Ende).
    let (a, b) = (Sta::new(), Sta::new());
    let mut d = duo_v3(&a, &b);
    d.events(Side::A);
    d.events(Side::B);
    let text = "Signiert, aber für jeden lesbar: Gruss aus Salzburg
";
    let sa = d.sid(Side::A);
    d.eng(Side::A).send_user(sa, text).unwrap();
    d.pump();
    let plain: Vec<String> = d
        .events(Side::B)
        .iter()
        .filter_map(|e| match e {
            Event::Monitor(m) => m.plain.clone(),
            _ => None,
        })
        .collect();
    assert_eq!(plain, vec![text.to_string()]);
}
