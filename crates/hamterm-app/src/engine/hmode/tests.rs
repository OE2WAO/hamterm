//! Tests des hamterm-Modus mit zwei Engines ohne Netz (`duo`).

use hamterm_ax25::Frame;

use super::duo::{
    duo, duo_filtered, duo_with, duo_with_versions, hamterm_infos, has_debug, text_of, Side,
};
use super::{HState, HamtermState, MSG_MODE_COMP, OFFER_TIMEOUT_MS};
use crate::engine::CommandReply;
use crate::hmode::frame::{self, BlockDecoder, Piece, CH_CHAT, HOLD_MS, MAX_PAYLOAD, OVERHEAD};
use crate::hmode::zchat::{ChatZ, Packed, DICT_VERSION, FLAG_RESET};

fn state(d: &super::duo::Duo, side: Side) -> HamtermState {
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

fn is_mode_line(info: &[u8]) -> bool {
    info.windows(13).any(|w| w == b"[hamterm:mode")
}

/// Ersetzt die Annahme von B durch `with` (Text), damit A sie nicht sieht.
fn replace_accept(with: &'static [u8]) -> impl FnMut(Side, &mut Frame) -> bool {
    move |side, f| {
        if side == Side::B && f.info.starts_with(b"[hamterm:mode ") {
            f.info = with.to_vec();
        }
        true
    }
}

#[tokio::test(start_paused = true)]
async fn caller_offers_and_both_go_active() {
    let mut d = duo();
    assert_eq!(state(&d, Side::A), HamtermState::Active);
    assert_eq!(state(&d, Side::B), HamtermState::Active);
    // Angebot/Annahme: je Richtung höchstens 2 Pakete und 200 Byte.
    for side in [Side::A, Side::B] {
        let lines: Vec<Vec<u8>> = d
            .iframes_from(side, 0)
            .into_iter()
            .filter(|i| is_mode_line(i))
            .collect();
        assert!(!lines.is_empty() && lines.len() <= 2, "{side:?}: {lines:?}");
        assert!(lines.iter().map(Vec::len).sum::<usize>() <= 200);
    }
    let a = hamterm_infos(&d.events(Side::A));
    let states: Vec<HamtermState> = a.iter().map(|i| i.state).collect();
    assert_eq!(states, vec![HamtermState::Offered, HamtermState::Active]);
    let last = a.last().unwrap();
    assert_eq!(last.protocol, 2);
    assert_eq!(last.dict, Some(DICT_VERSION));
    assert!(last.peer_caps.contains('H'), "{last:?}");
    assert!(last.peer_version.is_some());
    let b = hamterm_infos(&d.events(Side::B));
    assert_eq!(
        b.iter().map(|i| i.state).collect::<Vec<_>>(),
        vec![HamtermState::Active]
    );
    // Steuerzeilen erscheinen nicht im Terminal.
    assert!(!text_of(&d.events(Side::A)).contains("[hamterm"));
}

/// Winlink-Gateway-Sitzung: Die Gegenstelle (hier eine hamterm-Station)
/// schickt ihre Kennzeile gleich nach dem UA, noch bevor ein weiterer Befehl
/// käme. Die Sitzung ist ab dem Anlegen rein: kein Angebot, überhaupt
/// nichts von A, und B bleibt ohne Modus (keine Antwort im Abgriff).
#[tokio::test(start_paused = true)]
async fn gateway_session_ignores_greeting_right_after_ua() {
    let mut d = super::duo::duo_gateway();
    d.run_for(60_000).await;
    // Die Kennzeile von B kam an (sonst prüfte der Test nichts).
    assert!(
        !d.iframes_from(Side::B, 0).is_empty(),
        "B hat nach dem UA nichts gesendet"
    );
    let from_a = d.iframes_from(Side::A, 0);
    assert!(from_a.is_empty(), "A sendet von sich aus: {from_a:?}");
    assert!(!d.iframes_from(Side::B, 0).iter().any(|i| is_mode_line(i)));
    assert_eq!(state(&d, Side::A), HamtermState::Off);
    assert_eq!(state(&d, Side::B), HamtermState::Off);
    let s = &d.a.sessions[&d.sa];
    assert!(s.raw_tap && s.automation && s.pure);
    assert!(hamterm_infos(&d.events(Side::A)).is_empty());
}

#[tokio::test(start_paused = true)]
async fn no_offer_to_old_peer_or_when_disabled() {
    // B ohne Modus: Kennzeile ohne H → kein Angebot.
    let mut d = duo_with(|_| {}, |s| s.advanced.hamterm_mode = false);
    assert!(!d.iframes_from(Side::A, 0).iter().any(|i| is_mode_line(i)));
    assert_eq!(state(&d, Side::A), HamtermState::Off);
    // Angebot trotzdem (von Hand): B lehnt ab.
    let from = d.log.len();
    d.a.send_raw(d.sa, b"[hamterm:mode? 1]\r").unwrap();
    d.pump();
    let b_sent = d.iframes_from(Side::B, from);
    assert_eq!(b_sent, vec![b"[hamterm:mode -]\r".to_vec()]);
    assert_eq!(state(&d, Side::B), HamtermState::Off);
    // Text läuft wie bisher als Klartext.
    let from = d.log.len();
    d.a.send_user(d.sa, "Hallo\n").unwrap();
    d.pump();
    assert_eq!(d.iframes_from(Side::A, from), vec![b"Hallo\r".to_vec()]);
    assert!(text_of(&d.events(Side::B)).contains("Hallo\n"));

    // A ohne Modus: kein Angebot, obwohl B H meldet.
    let d = duo_with(|s| s.advanced.hamterm_mode = false, |_| {});
    assert!(!d.iframes_from(Side::A, 0).iter().any(|i| is_mode_line(i)));
    assert_eq!(state(&d, Side::A), HamtermState::Off);
    assert_eq!(state(&d, Side::B), HamtermState::Off);
}

#[tokio::test(start_paused = true)]
async fn unanswered_offer_falls_back_after_timeout() {
    let mut d = duo_filtered(|_| {}, |_| {}, replace_accept(b"~\r"));
    assert_eq!(state(&d, Side::A), HamtermState::Offered);
    d.events(Side::A);
    let from = d.log.len();
    // Standard: T1 3 s × N2 10 + 10 s = 40 s (über OFFER_TIMEOUT_MS).
    let wait = super::offer_ms(&hamterm_ax25::LinkParams::default());
    assert_eq!(wait, 40_000);
    d.run_for(wait - 1).await;
    assert_eq!(state(&d, Side::A), HamtermState::Offered);
    d.run_for(2).await;
    assert_eq!(state(&d, Side::A), HamtermState::Off);
    let ev = d.events(Side::A);
    let infos = hamterm_infos(&ev);
    assert_eq!(infos.len(), 1, "{infos:?}");
    assert_eq!(infos[0].state, HamtermState::Off);
    assert!(infos[0].reason.is_some());
    assert!(has_debug(&ev, "hamterm-Modus: keine Antwort von OE5DXL"));
    assert!(
        d.iframes_from(Side::A, from).is_empty(),
        "nichts weiter gesendet"
    );
}

#[tokio::test(start_paused = true)]
async fn bad_accept_or_reject_goes_off() {
    for (line, needle) in [
        (&b"[hamterm:mode 9]\r"[..], "Version"),
        (b"[hamterm:mode -]\r", "abgelehnt"),
    ] {
        let mut d = duo_filtered(
            |_| {},
            |_| {},
            move |side, f| {
                if side == Side::B && f.info.starts_with(b"[hamterm:mode ") {
                    f.info = line.to_vec();
                }
                true
            },
        );
        assert_eq!(state(&d, Side::A), HamtermState::Off);
        let infos = hamterm_infos(&d.events(Side::A));
        let last = infos.last().unwrap();
        assert_eq!(last.state, HamtermState::Off);
        assert!(last.reason.as_deref().unwrap().contains(needle), "{last:?}");
        if needle == "Version" {
            // BYE holt B (hat schon umgeschaltet) zurück.
            assert_eq!(state(&d, Side::B), HamtermState::Off);
            assert!(!text_of(&d.events(Side::B)).contains('\u{241a}'));
        }
        // Spätere Annahme ohne Angebot: A bleibt aus, BYE geht hinaus.
        let ev = {
            d.b.send_raw(d.sb, b"[hamterm:mode 1]\r").unwrap();
            d.pump();
            d.events(Side::A)
        };
        assert_eq!(state(&d, Side::A), HamtermState::Off);
        assert!(has_debug(&ev, "ohne Angebot"), "{ev:#?}");
        assert_eq!(state(&d, Side::B), HamtermState::Off);
    }
}

#[tokio::test(start_paused = true)]
async fn late_accept_after_timeout_sends_bye() {
    let mut d = duo_filtered(|_| {}, |_| {}, replace_accept(b"~\r"));
    assert_eq!(state(&d, Side::B), HamtermState::Active);
    d.run_for(super::offer_ms(&hamterm_ax25::LinkParams::default()) + 1)
        .await;
    assert_eq!(state(&d, Side::A), HamtermState::Off);
    d.events(Side::A);
    d.events(Side::B);
    let from = d.log.len();
    d.b.send_raw(d.sb, b"[hamterm:mode 1]\r").unwrap();
    d.pump();
    let bye = d.iframes_from(Side::A, from);
    assert_eq!(bye.len(), 1, "genau ein BYE");
    assert_eq!(
        frame::describe(&bye[0]).as_deref(),
        Some("hamterm CTRL/0 0 B")
    );
    assert_eq!(state(&d, Side::A), HamtermState::Off);
    assert_eq!(state(&d, Side::B), HamtermState::Off);
    let infos = hamterm_infos(&d.events(Side::B));
    assert_eq!(infos.last().map(|i| i.state), Some(HamtermState::Off));
    // Zustellung des BYE wird nicht gemeldet.
    d.run_for(5_000).await;
    assert!(!d
        .events(Side::A)
        .iter()
        .any(|e| matches!(e, crate::engine::Event::Delivered { .. })));
}

#[tokio::test(start_paused = true)]
async fn comp_typed_while_offered_ends_both() {
    // Erste Aussendung der Annahme verlieren: sie kommt erst nach T1 wieder.
    let mut dropped = false;
    let mut d = duo_filtered(
        |_| {},
        |_| {},
        move |side, f| {
            if side == Side::B && f.info.starts_with(b"[hamterm:mode ") && !dropped {
                dropped = true;
                return false;
            }
            true
        },
    );
    assert_eq!(state(&d, Side::A), HamtermState::Offered);
    assert_eq!(state(&d, Side::B), HamtermState::Active);
    // Dateiübertragungen sind während der Absprache gesperrt; eine getippte
    // //COMP-Zeile schaltet aber noch ein.
    let path = d.dir.path().join("t.txt");
    std::fs::write(&path, "Hallo Datei\n".repeat(50)).unwrap();
    assert_eq!(
        d.a.send_file(
            d.sa,
            &path,
            crate::engine::TxCompression::Huffman,
            crate::engine::TransferProtocol::AutoBin,
        ),
        Err(super::MSG_MODE_WAIT.to_string())
    );
    assert!(!d.a.sessions[&d.sa].comp);
    d.a.send_user(d.sa, "//COMP 1\n").unwrap();
    assert!(d.a.sessions[&d.sa].comp);
    d.run_for(20_000).await;
    assert_eq!(state(&d, Side::A), HamtermState::Off);
    assert_eq!(state(&d, Side::B), HamtermState::Off);
    let ea = d.events(Side::A);
    let eb = d.events(Side::B);
    let infos = hamterm_infos(&ea);
    assert_eq!(
        infos.last().and_then(|i| i.reason.as_deref()),
        Some("//COMP inzwischen aktiv"),
        "{infos:?}"
    );
    // B folgt der Zeile //COMP 1 von A (das BYE kommt gepackt an).
    assert!(eb.iter().any(|e| matches!(
        e,
        crate::engine::Event::Compression {
            on: true,
            by_peer: true,
            ..
        }
    )));
    assert_eq!(d.a.sessions[&d.sa].comp, d.b.sessions[&d.sb].comp);
    for t in [text_of(&ea), text_of(&eb)] {
        assert!(
            !t.contains('\u{241a}') && !t.contains('\u{fffd}') && !t.contains('\u{ff}'),
            "kein Datenmüll: {t:?}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn accept_and_block_in_one_frame() {
    let chat = frame::encode(&frame::Block {
        channel: CH_CHAT,
        kind: 0,
        payload: b"hallo".to_vec(),
    })
    .unwrap();
    let mut d = duo_filtered(
        |_| {},
        |_| {},
        move |side, f| {
            if side == Side::B && f.info.starts_with(b"[hamterm:mode ") {
                f.info.extend_from_slice(&chat);
            }
            true
        },
    );
    assert_eq!(state(&d, Side::A), HamtermState::Active);
    assert_eq!(text_of(&d.events(Side::A)), "hallo");
}

#[tokio::test(start_paused = true)]
async fn accept_line_without_sid_sends_nothing() {
    // A erkennt B nicht als hamterm (Kennzeile unkenntlich): kein Angebot.
    let mut d = duo_filtered(
        |_| {},
        |_| {},
        |side, f| {
            if side == Side::B && f.info.starts_with(b"[hamterm-") {
                f.info = b"~\r".to_vec();
            }
            true
        },
    );
    assert_eq!(state(&d, Side::A), HamtermState::Off);
    d.events(Side::A);
    let from = d.log.len();
    // Etwa eine Box, die eine Mail mit dieser Zeile zeigt.
    d.b.send_raw(d.sb, b"[hamterm:mode 1]\r").unwrap();
    d.run_for(5_000).await;
    assert!(d.iframes_from(Side::A, from).is_empty(), "kein BYE");
    assert!(has_debug(&d.events(Side::A), "ohne Kennzeile"));
}

#[tokio::test(start_paused = true)]
async fn blocks_after_bad_accept_are_dropped() {
    let chat = frame::encode(&frame::Block {
        channel: CH_CHAT,
        kind: 0,
        payload: b"hallo".to_vec(),
    })
    .unwrap();
    let mut d = duo_filtered(
        |_| {},
        |_| {},
        move |side, f| {
            if side == Side::B && f.info.starts_with(b"[hamterm:mode ") {
                f.info = b"[hamterm:mode 9]\r".to_vec();
                f.info.extend_from_slice(&chat);
            }
            true
        },
    );
    assert_eq!(state(&d, Side::A), HamtermState::Off);
    let ev = d.events(Side::A);
    let t = text_of(&ev);
    assert!(!t.contains("hallo") && !t.contains('\u{241a}'), "{t:?}");
    assert!(has_debug(&ev, "nach verworfener Annahme verworfen"));
}

#[tokio::test(start_paused = true)]
async fn offer_without_sid_is_ignored() {
    // B sieht die Kennzeile von A nicht: das Angebot bleibt unbeantwortet.
    let mut d = duo_filtered(
        |_| {},
        |_| {},
        |side, f| {
            if side == Side::A && f.info.starts_with(b"[hamterm-") {
                f.info = b"~\r".to_vec();
            }
            true
        },
    );
    assert_eq!(state(&d, Side::A), HamtermState::Offered);
    assert_eq!(state(&d, Side::B), HamtermState::Off);
    assert!(!d.iframes_from(Side::B, 0).iter().any(|i| is_mode_line(i)));
    assert!(has_debug(&d.events(Side::B), "ohne Kennzeile"));
}

#[tokio::test(start_paused = true)]
async fn chat_roundtrip_and_overhead() {
    // Version 1 (wie 5a): Chat roh als CHAT/0.
    let mut d = duo_with_versions(1, 1);
    d.events(Side::B);
    let text = "Hallo OM, 73 de OE2WAO";
    let before = d.a.sessions[&d.sa].link.stats().tx_bytes;
    let from = d.log.len();
    assert!(matches!(
        d.a.send_user(d.sa, text),
        Ok(CommandReply::Sent(_))
    ));
    d.pump();
    let after = d.a.sessions[&d.sa].link.stats().tx_bytes;
    assert_eq!(after - before, (text.len() + OVERHEAD) as u64);
    let sent = d.iframes_from(Side::A, from);
    assert_eq!(sent.len(), 1);
    assert_eq!(
        frame::describe(&sent[0]).as_deref(),
        Some("hamterm CHAT/0 22 B")
    );
    assert_eq!(text_of(&d.events(Side::B)), text);
    // Und zurück.
    d.b.send_user(d.sb, "73 OM\n").unwrap();
    d.pump();
    assert_eq!(text_of(&d.events(Side::A)), "73 OM\n");
}

/// Monitor-Einträge mit Klartext gepackten Chats.
fn monitor_plain(ev: &[crate::engine::Event]) -> Vec<(crate::monitor::Dir, String)> {
    ev.iter()
        .filter_map(|e| match e {
            crate::engine::Event::Monitor(m) => m.plain.clone().map(|p| (m.dir, p)),
            _ => None,
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn monitor_shows_air_bytes_and_plain_text_of_packed_chat() {
    // Version 2: gepackter Chat (CHAT/1). Beide Monitore zeigen die
    // tatsächlich gesendeten Bytes und darunter den Klartext.
    let mut d = duo_with_versions(2, 2);
    d.events(Side::A);
    d.events(Side::B);
    let text = "Hallo OM, das Wetter in Salzburg ist heute sehr schön, 73 de OE2WAO
";
    d.a.send_user(d.sa, text).unwrap();
    d.pump();
    let ea = d.events(Side::A);
    let eb = d.events(Side::B);
    assert_eq!(
        monitor_plain(&ea),
        vec![(crate::monitor::Dir::Tx, text.to_string())]
    );
    assert_eq!(
        monitor_plain(&eb),
        vec![(crate::monitor::Dir::Rx, text.to_string())]
    );
    let air = ea
        .iter()
        .find_map(|e| match e {
            crate::engine::Event::Monitor(m) if m.plain.is_some() => Some(m.text.clone()),
            _ => None,
        })
        .unwrap();
    assert!(air.starts_with("hamterm CHAT/1 Z"), "{air}");
    assert!(!air.contains("Salzburg"), "gepackt über die Luft: {air}");
}

#[tokio::test(start_paused = true)]
async fn long_umlaut_text_split_on_char_boundaries() {
    let mut d = duo();
    d.events(Side::A);
    d.events(Side::B);
    let text = format!("{}\n", "ä".repeat(600));
    let from = d.log.len();
    d.a.send_user(d.sa, &text).unwrap();
    // Fenster voll: der Rest geht nach den Bestätigungen (T2) hinaus.
    d.run_for(5_000).await;
    let wire: Vec<u8> = d.iframes_from(Side::A, from).concat();
    let pieces = BlockDecoder::new().push(&wire, 0);
    assert!(pieces.len() > 1);
    for p in &pieces {
        let Piece::Block(b) = p else {
            panic!("nur Blöcke erwartet: {p:?}")
        };
        assert_eq!(b.channel, CH_CHAT);
        assert!(b.payload.len() <= MAX_PAYLOAD);
        if b.kind == 0 {
            assert!(std::str::from_utf8(&b.payload).is_ok(), "Zeichengrenze");
        }
    }
    assert_eq!(text_of(&d.events(Side::B)), text);
    // Zustellung nur für das letzte Stück gemeldet.
    let delivered = d
        .events(Side::A)
        .iter()
        .filter(|e| matches!(e, crate::engine::Event::Delivered { .. }))
        .count();
    assert_eq!(delivered, 1);
}

#[tokio::test(start_paused = true)]
async fn typed_comp_line_is_chat_in_mode() {
    let mut d = duo();
    d.events(Side::B);
    d.a.send_user(d.sa, "//COMP 1").unwrap();
    d.pump();
    assert!(!d.a.sessions[&d.sa].comp);
    assert_eq!(text_of(&d.events(Side::B)), "//COMP 1");
    assert!(!d.b.sessions[&d.sb].comp);
}

#[tokio::test(start_paused = true)]
async fn node_text_ends_mode_on_reconnect() {
    let mut d = duo();
    d.events(Side::A);
    d.b.send_raw(d.sb, b"*** reconnected to OE2XZR\r").unwrap();
    d.pump();
    let ev = d.events(Side::A);
    assert_eq!(text_of(&ev), "*** reconnected to OE2XZR\n");
    assert!(ev
        .iter()
        .any(|e| matches!(e, crate::engine::Event::SessionHops { .. })));
    let infos = hamterm_infos(&ev);
    assert_eq!(infos.last().map(|i| i.state), Some(HamtermState::Off));
    assert_eq!(state(&d, Side::A), HamtermState::Off);
    let from = d.log.len();
    d.a.send_user(d.sa, "hi\n").unwrap();
    d.pump();
    assert_eq!(d.iframes_from(Side::A, from), vec![b"hi\r".to_vec()]);
}

#[tokio::test(start_paused = true)]
async fn bye_block_ends_mode_on_both_sides() {
    let mut d = duo();
    d.events(Side::A);
    d.b.hm_end(d.sb, "Einstellung aus", true);
    d.pump();
    assert_eq!(state(&d, Side::B), HamtermState::Off);
    assert_eq!(state(&d, Side::A), HamtermState::Off);
    let infos = hamterm_infos(&d.events(Side::A));
    assert_eq!(
        infos.last().and_then(|i| i.reason.clone()).as_deref(),
        Some("Gegenstelle hat den hamterm-Modus beendet")
    );
    // Kein Text aus dem Block.
    assert_eq!(text_of(&d.events(Side::A)), "");
}

#[tokio::test(start_paused = true)]
async fn held_block_start_waits_in_mode_released_at_end() {
    let mut d = duo();
    d.events(Side::A);
    // Anfang eines Blocks, der nie vollständig wird.
    d.b.send_raw(d.sb, &[b'x', 0x1A, 0x68, 0x10, 40, b'y'])
        .unwrap();
    d.pump();
    assert_eq!(text_of(&d.events(Side::A)), "x");
    // Im Modus keine Frist: bleibt gehalten.
    d.run_for(3 * HOLD_MS).await;
    assert_eq!(text_of(&d.events(Side::A)), "");
    assert_eq!(state(&d, Side::A), HamtermState::Active);
    // Modusende gibt ihn als Text frei.
    d.a.hm_end(d.sa, "Test", true);
    let t = text_of(&d.events(Side::A));
    assert!(t.ends_with("h\u{2410}(y"), "{t:?}");
}

#[tokio::test(start_paused = true)]
async fn block_split_over_frames_15s_apart_stays_block() {
    let mut d = duo();
    d.events(Side::A);
    let wire = frame::encode(&frame::Block {
        channel: CH_CHAT,
        kind: 0,
        payload: b"Hallo ueber den Knoten\r".to_vec(),
    })
    .unwrap();
    // Ein Knoten teilt den Block; das zweite Stück kommt erst nach 15 s.
    d.b.send_raw(d.sb, &wire[..10]).unwrap();
    d.pump();
    d.run_for(15_000).await;
    assert_eq!(text_of(&d.events(Side::A)), "");
    d.b.send_raw(d.sb, &wire[10..]).unwrap();
    d.pump();
    assert_eq!(text_of(&d.events(Side::A)), "Hallo ueber den Knoten\n");
    assert_eq!(state(&d, Side::A), HamtermState::Active);
}

#[tokio::test(start_paused = true)]
async fn offer_pending_then_disconnect_clears() {
    let mut d = duo_filtered(|_| {}, |_| {}, replace_accept(b"~\r"));
    assert_eq!(state(&d, Side::A), HamtermState::Offered);
    d.events(Side::A);
    d.a.disconnect(d.sa).unwrap();
    d.pump();
    assert_eq!(state(&d, Side::A), HamtermState::Off);
    let infos = hamterm_infos(&d.events(Side::A));
    assert_eq!(infos.last().map(|i| i.state), Some(HamtermState::Off));
    let s = &d.a.sessions[&d.sa];
    assert_eq!(s.hmode.deadline(), None);
    // Nur noch die Aufräumfrist.
    assert!(d
        .a
        .next_deadline()
        .is_some_and(|t| t > OFFER_TIMEOUT_MS + d.a.now_ms()));
}

#[tokio::test(start_paused = true)]
async fn comp_refused_in_mode() {
    let mut d = duo();
    assert_eq!(
        d.a.set_compression(d.sa, true),
        Err(MSG_MODE_COMP.to_string())
    );
    assert!(!d.a.sessions[&d.sa].comp);
    assert_eq!(d.a.set_compression(d.sa, false), Ok(CommandReply::None));
}

#[tokio::test(start_paused = true)]
async fn stats_reported_at_most_every_second() {
    let mut d = duo();
    d.events(Side::A);
    for _ in 0..3 {
        d.a.send_user(d.sa, "abc").unwrap();
        d.pump();
    }
    assert!(hamterm_infos(&d.events(Side::A)).is_empty(), "nicht sofort");
    d.run_for(1_000).await;
    let infos = hamterm_infos(&d.events(Side::A));
    assert_eq!(infos.len(), 1, "{infos:?}");
    let st = infos[0].stats;
    assert_eq!((st.blocks_tx, st.payload_tx, st.wire_tx), (3, 9, 27));
    d.run_for(5_000).await;
    assert!(hamterm_infos(&d.events(Side::A)).is_empty(), "unverändert");
}

#[tokio::test(start_paused = true)]
async fn chat_after_bye_is_text_file_block_dropped() {
    let mut d = duo();
    d.events(Side::A);
    // B beendet den Modus; ein Chat- und ein Dateiblock, die das BYE
    // gekreuzt haben, folgen unmittelbar.
    d.b.hm_end(d.sb, "Einstellung aus", true);
    let chat = frame::encode(&frame::Block {
        channel: CH_CHAT,
        kind: 0,
        payload: b"noch schnell\r".to_vec(),
    })
    .unwrap();
    let file = frame::encode(&frame::Block {
        channel: frame::CH_FILE,
        kind: 3,
        payload: vec![1, 2, 3],
    })
    .unwrap();
    d.b.send_raw(d.sb, &chat).unwrap();
    d.b.send_raw(d.sb, &file).unwrap();
    d.b.send_raw(d.sb, b"Klartext\r").unwrap();
    d.run_for(2_000).await;
    assert_eq!(state(&d, Side::A), HamtermState::Off);
    let ev = d.events(Side::A);
    assert_eq!(text_of(&ev), "noch schnell\nKlartext\n");
    assert!(has_debug(&ev, "1 nachlaufende Blöcke verworfen"));
}

#[test]
fn tail_duration_from_link_params() {
    let p = hamterm_ax25::LinkParams::default();
    assert_eq!(super::tail_ms(&p), 40_000);
    let slow = hamterm_ax25::LinkParams {
        t1_init_ms: 15_000,
        n2: 10,
        ..p.clone()
    };
    assert_eq!(super::tail_ms(&slow), 160_000);
    let fast = hamterm_ax25::LinkParams {
        t1_init_ms: 1_000,
        n2: 3,
        ..p
    };
    assert_eq!(super::tail_ms(&fast), super::TAIL_MS);
    // Angebotsfrist ebenso, mindestens OFFER_TIMEOUT_MS.
    assert_eq!(super::offer_ms(&slow), 160_000);
    assert_eq!(super::offer_ms(&fast), OFFER_TIMEOUT_MS);
}

#[tokio::test(start_paused = true)]
async fn reset_on_one_side_sends_bye_to_other() {
    // Über einen Knoten: nur der Link von A wird neu aufgebaut, B merkt
    // davon nichts und bliebe ohne BYE im Modus.
    let mut d = duo();
    d.events(Side::A);
    d.events(Side::B);
    let from = d.log.len();
    d.a.handle_outputs(d.sa, vec![hamterm_ax25::LinkOutput::Reset]);
    d.pump();
    assert_eq!(state(&d, Side::A), HamtermState::Off);
    assert_eq!(state(&d, Side::B), HamtermState::Off);
    let sent = d.iframes_from(Side::A, from);
    assert_eq!(sent.len(), 1, "genau ein BYE");
    assert_eq!(
        frame::describe(&sent[0]).as_deref(),
        Some("hamterm CTRL/0 0 B")
    );
    let eb = d.events(Side::B);
    assert_eq!(
        hamterm_infos(&eb)
            .last()
            .and_then(|i| i.reason.clone())
            .as_deref(),
        Some("Gegenstelle hat den hamterm-Modus beendet")
    );
    assert_eq!(text_of(&eb), "");
    // Zustellung des BYE wird nicht gemeldet.
    d.run_for(5_000).await;
    assert!(!d
        .events(Side::A)
        .iter()
        .any(|e| matches!(e, crate::engine::Event::Delivered { .. })));
}

#[tokio::test(start_paused = true)]
async fn no_offer_to_station_listed_as_mailbox() {
    let db = crate::store::Store::open_memory().unwrap();
    db.save_station(
        &crate::store::Station {
            call: "OE5DXL".into(),
            kind: crate::store::StationKind::Mailbox,
            ..Default::default()
        },
        None,
    )
    .unwrap();
    let mut d = super::duo::duo_prep(
        |_| {},
        |_| {},
        |_, _| true,
        hamterm_ax25::LinkParams::default(),
        move |e| e.directory = Some(Box::new(db)),
    );
    assert!(!d.iframes_from(Side::A, 0).iter().any(|i| is_mode_line(i)));
    assert_eq!(state(&d, Side::A), HamtermState::Off);
    assert_eq!(state(&d, Side::B), HamtermState::Off);
    assert!(has_debug(&d.events(Side::A), "als Mailbox eingetragen"));
    // Als Benutzer eingetragen: Angebot wie sonst.
    let db = crate::store::Store::open_memory().unwrap();
    db.save_station(
        &crate::store::Station {
            call: "OE5DXL".into(),
            kind: crate::store::StationKind::User,
            ..Default::default()
        },
        None,
    )
    .unwrap();
    let d = super::duo::duo_prep(
        |_| {},
        |_| {},
        |_, _| true,
        hamterm_ax25::LinkParams::default(),
        move |e| e.directory = Some(Box::new(db)),
    );
    assert_eq!(state(&d, Side::A), HamtermState::Active);
}

#[tokio::test(start_paused = true)]
async fn late_accept_starts_tail_for_blocks_in_flight() {
    let mut d = duo_filtered(|_| {}, |_| {}, replace_accept(b"~\r"));
    d.run_for(super::offer_ms(&hamterm_ax25::LinkParams::default()) + 1)
        .await;
    assert_eq!(state(&d, Side::A), HamtermState::Off);
    d.events(Side::A);
    // B ist im Modus: verspätete Annahme, danach schon Blöcke unterwegs.
    let chat = frame::encode(&frame::Block {
        channel: CH_CHAT,
        kind: 0,
        payload: b"schon im Modus\r".to_vec(),
    })
    .unwrap();
    let file = frame::encode(&frame::Block {
        channel: frame::CH_FILE,
        kind: 3,
        payload: vec![1, 2, 3],
    })
    .unwrap();
    d.b.send_raw(d.sb, b"[hamterm:mode 1]\r").unwrap();
    d.b.send_raw(d.sb, &chat).unwrap();
    d.b.send_raw(d.sb, &file).unwrap();
    d.pump();
    let ev = d.events(Side::A);
    assert_eq!(text_of(&ev), "schon im Modus\n");
    assert!(has_debug(&ev, "1 nachlaufende Blöcke verworfen"), "{ev:#?}");
    assert!(d.a.sessions[&d.sa].hm_tail.is_some());
    assert_eq!(state(&d, Side::B), HamtermState::Off);
}

#[tokio::test(start_paused = true)]
async fn station_data_request_and_reply_while_active() {
    let db = crate::store::Store::open_memory().unwrap();
    let mut d = super::duo::duo_prep(
        |_| {},
        |s| {
            s.calls[0].name = "Rudi".into();
            s.calls[0].qth = "Linz".into();
        },
        |_, _| true,
        hamterm_ax25::LinkParams::default(),
        move |e| e.directory = Some(Box::new(db)),
    );
    assert_eq!(state(&d, Side::A), HamtermState::Active);
    d.events(Side::A);
    d.events(Side::B);
    let from = d.log.len();
    assert_eq!(d.a.fetch_peer_info(d.sa), Ok(CommandReply::None));
    d.pump();
    // Anfrage und Antwort gehen als Klartext, nicht als Blöcke.
    let asked = d.iframes_from(Side::A, from);
    assert_eq!(asked, vec![b"[hamterm:info?]\r".to_vec()]);
    let replied = d.iframes_from(Side::B, from);
    assert_eq!(replied.len(), 1);
    assert!(replied[0].starts_with(b"[hamterm:info "), "{replied:?}");
    let ea = d.events(Side::A);
    let outcome = ea
        .iter()
        .find_map(|e| match e {
            crate::engine::Event::PeerInfoResult { outcome, .. } => Some(outcome.clone()),
            _ => None,
        })
        .expect("Ergebnis");
    assert!(
        matches!(
            &outcome,
            crate::engine::PeerInfoOutcome::Merged { created: true, .. }
        ),
        "{outcome:?}"
    );
    // Keine Steuerzeile im Terminal, Modus bleibt.
    assert_eq!(text_of(&ea), "");
    assert_eq!(text_of(&d.events(Side::B)), "");
    assert_eq!(state(&d, Side::A), HamtermState::Active);
    assert_eq!(state(&d, Side::B), HamtermState::Active);
}

/// Nachrichten aus `samples.txt` (je Zeile, Zeilenende `\n`).
fn sample_lines() -> Vec<String> {
    include_str!("../../hmode/dict/samples.txt")
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| format!("{l}\n"))
        .collect()
}

/// Blöcke in den I-Frames einer Seite ab `from`.
fn blocks_from(d: &super::duo::Duo, side: Side, from: usize) -> Vec<frame::Block> {
    let wire: Vec<u8> = d.iframes_from(side, from).concat();
    BlockDecoder::new()
        .push(&wire, 0)
        .into_iter()
        .filter_map(|p| match p {
            Piece::Block(b) => Some(b),
            Piece::Text(_) => None,
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn v2_chat_is_compressed() {
    let mut d = duo();
    d.events(Side::A);
    d.events(Side::B);
    let msg = &sample_lines()[0];
    let from = d.log.len();
    d.a.send_user(d.sa, msg).unwrap();
    d.pump();
    let blocks = blocks_from(&d, Side::A, from);
    assert_eq!(blocks.len(), 1, "{blocks:?}");
    assert_eq!((blocks[0].channel, blocks[0].kind), (CH_CHAT, 1));
    assert!(blocks[0].payload.len() < msg.len());
    assert_eq!(text_of(&d.events(Side::B)), *msg);
    // Monitor nennt die gepackte Art.
    let info = d.iframes_from(Side::A, from);
    let desc = frame::describe(&info[0]).unwrap();
    assert!(desc.starts_with("hamterm CHAT/1 Z "), "{desc}");
    // Zähler: gesendet weniger als Klartext, bei B spiegelbildlich.
    d.run_for(1_000).await;
    let st = hamterm_infos(&d.events(Side::A)).last().unwrap().stats;
    assert_eq!(st.chat_raw_tx, msg.len() as u64);
    assert_eq!(st.chat_sent_tx, blocks[0].payload.len() as u64);
    assert!(st.chat_sent_tx < st.chat_raw_tx, "{st:?}");
    let sb = hamterm_infos(&d.events(Side::B)).last().unwrap().stats;
    assert_eq!(
        (sb.chat_raw_rx, sb.chat_sent_rx),
        (st.chat_raw_tx, st.chat_sent_tx)
    );
    // Alle Proben in beide Richtungen, Verlauf über die Verbindung.
    let (mut to_b, mut to_a) = (String::new(), String::new());
    for (i, m) in sample_lines().iter().enumerate() {
        if i % 2 == 0 {
            d.a.send_user(d.sa, m).unwrap();
            to_b.push_str(m);
        } else {
            d.b.send_user(d.sb, m).unwrap();
            to_a.push_str(m);
        }
        d.run_for(500).await;
    }
    d.run_for(10_000).await;
    assert_eq!(text_of(&d.events(Side::B)), to_b);
    assert_eq!(text_of(&d.events(Side::A)), to_a);
    assert_eq!(state(&d, Side::A), HamtermState::Active);
}

#[tokio::test(start_paused = true)]
async fn v1_peer_gets_raw_chat() {
    for (a_max, b_max) in [(2, 1), (1, 2)] {
        let mut d = duo_with_versions(a_max, b_max);
        assert_eq!(state(&d, Side::A), HamtermState::Active);
        let ia = hamterm_infos(&d.events(Side::A));
        let last = ia.last().unwrap();
        assert_eq!((last.protocol, last.dict), (1, None), "{a_max}/{b_max}");
        let ib = hamterm_infos(&d.events(Side::B));
        assert_eq!(ib.last().map(|i| i.protocol), Some(1));
        let msg = &sample_lines()[0];
        let from = d.log.len();
        d.a.send_user(d.sa, msg).unwrap();
        d.b.send_user(d.sb, msg).unwrap();
        d.pump();
        for side in [Side::A, Side::B] {
            let blocks = blocks_from(&d, side, from);
            assert!(!blocks.is_empty());
            assert!(blocks.iter().all(|b| b.kind == 0), "{side:?}: {blocks:?}");
        }
        assert_eq!(text_of(&d.events(Side::B)), *msg);
        assert_eq!(text_of(&d.events(Side::A)), *msg);
    }
}

/// CHAT/1-Blöcke, gepackt wie von einem frischen Sender.
fn packed_blocks(msgs: &[&str]) -> Vec<Vec<u8>> {
    let mut z = ChatZ::new();
    msgs.iter()
        .map(|m| {
            let raw = m.replace('\n', "\r");
            let Packed::Z(payload) = z.pack(raw.as_bytes()) else {
                panic!("nicht gepackt: {m:?}")
            };
            frame::encode(&frame::Block {
                channel: CH_CHAT,
                kind: 1,
                payload,
            })
            .unwrap()
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn split_and_merged_packets() {
    let lines = sample_lines();
    let msgs: Vec<&str> = lines.iter().take(4).map(String::as_str).collect();
    let wire = packed_blocks(&msgs);
    let mut d = duo();
    d.events(Side::A);
    // Erster Block byteweise (Knoten teilt), dann zwei Blöcke in einem Paket,
    // dann der vierte über zwei Pakete verteilt, mit Folgetext im zweiten.
    for b in &wire[0] {
        d.b.send_raw(d.sb, &[*b]).unwrap();
        d.run_for(100).await;
    }
    d.b.send_raw(d.sb, &[wire[1].clone(), wire[2].clone()].concat())
        .unwrap();
    let cut = wire[3].len() / 2;
    d.b.send_raw(d.sb, &wire[3][..cut]).unwrap();
    d.run_for(1_000).await;
    d.b.send_raw(d.sb, &[&wire[3][cut..], b"Klartext\r"].concat())
        .unwrap();
    d.run_for(5_000).await;
    assert_eq!(
        text_of(&d.events(Side::A)),
        format!("{}Klartext\n", msgs.concat())
    );
    assert_eq!(state(&d, Side::A), HamtermState::Active);
}

/// Wer später dazukommt, soll bald mitlesen können: Der erste Block nach dem
/// Modusbeginn und der erste nach 15 Minuten laden neu vor.
#[tokio::test(start_paused = true)]
async fn chat_reloads_dictionary_every_15_minutes() {
    let mut d = duo();
    d.events(Side::B);
    let lines = sample_lines();
    let mut sent = String::new();
    let mut flags = Vec::new();
    for (n, wait) in [1_000, 800_000, 120_000, 1_000].into_iter().enumerate() {
        let from = d.log.len();
        d.a.send_user(d.sa, &lines[n]).unwrap();
        d.run_for(wait).await;
        sent += &lines[n];
        let blocks = blocks_from(&d, Side::A, from);
        assert_eq!(blocks[0].kind, 1, "gepackt: {blocks:?}");
        flags.push(blocks[0].payload[0] & FLAG_RESET);
    }
    // Gesendet nach 0 s, 1 s, 801 s und 921 s.
    assert_eq!(flags, [FLAG_RESET, 0, 0, FLAG_RESET]);
    assert_eq!(text_of(&d.events(Side::B)), sent);
}

#[tokio::test(start_paused = true)]
async fn incompressible_chat_roundtrip() {
    let mut d = duo();
    d.events(Side::B);
    // 64 verschiedene Emoji in gestreuter Reihenfolge: kaum Wiederholung.
    let emoji: String = (0..64u32)
        .map(|i| char::from_u32(0x1F300 + (i * 37) % 0x300).unwrap())
        .collect();
    let emoji = format!("{emoji}\n");
    let normal = sample_lines()[1].clone();
    let from = d.log.len();
    d.a.send_user(d.sa, &emoji).unwrap();
    d.run_for(3_000).await;
    let mid = d.log.len();
    d.a.send_user(d.sa, &normal).unwrap();
    d.run_for(3_000).await;
    let first = blocks_from(&d, Side::A, from);
    assert!(first.iter().any(|b| b.kind == 0), "Emoji roh: {first:?}");
    let second = blocks_from(&d, Side::A, mid);
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].kind, 1, "danach wieder gepackt");
    assert_eq!(
        second[0].payload[0] & FLAG_RESET,
        FLAG_RESET,
        "nach Roh neu vorgeladen"
    );
    assert_eq!(text_of(&d.events(Side::B)), format!("{emoji}{normal}"));
}

#[tokio::test(start_paused = true)]
async fn corrupt_z_ends_mode() {
    let mut d = duo();
    d.events(Side::A);
    let msg = "Lagemeldung: Strom in Sektor 3 ausgefallen, Notstrom läuft\r";
    let Packed::Z(mut payload) = ChatZ::new().pack(msg.as_bytes()) else {
        panic!("nicht gepackt")
    };
    payload.truncate(payload.len() / 2);
    let wire = frame::encode(&frame::Block {
        channel: CH_CHAT,
        kind: 1,
        payload,
    })
    .unwrap();
    let from = d.log.len();
    d.b.send_raw(d.sb, &wire).unwrap();
    d.pump();
    assert_eq!(state(&d, Side::A), HamtermState::Off);
    let ev = d.events(Side::A);
    assert_eq!(
        hamterm_infos(&ev)
            .last()
            .and_then(|i| i.reason.clone())
            .as_deref(),
        Some("Kompressionsfehler")
    );
    assert!(has_debug(&ev, "Kompressionsfehler: "), "{ev:#?}");
    assert_eq!(text_of(&ev), "", "kein Zeichensalat");
    let sent = d.iframes_from(Side::A, from);
    assert_eq!(sent.len(), 1, "genau ein BYE");
    assert_eq!(
        frame::describe(&sent[0]).as_deref(),
        Some("hamterm CTRL/0 0 B")
    );
    assert_eq!(state(&d, Side::B), HamtermState::Off);
}

#[tokio::test(start_paused = true)]
async fn z_chat_crossing_bye_is_shown_in_tail() {
    let lines = sample_lines();
    let wire = packed_blocks(&[&lines[0], &lines[1]]);
    let mut d = duo();
    d.events(Side::A);
    d.b.send_raw(d.sb, &wire[0]).unwrap();
    d.pump();
    // B beendet den Modus; der nächste gepackte Block hat das BYE gekreuzt.
    d.b.hm_end(d.sb, "Einstellung aus", true);
    d.b.send_raw(d.sb, &wire[1]).unwrap();
    d.run_for(2_000).await;
    assert_eq!(state(&d, Side::A), HamtermState::Off);
    let ev = d.events(Side::A);
    assert_eq!(text_of(&ev), format!("{}{}", lines[0], lines[1]));
    assert!(!has_debug(&ev, "nachlaufende Blöcke verworfen"), "{ev:#?}");
}

#[tokio::test(start_paused = true)]
async fn z_chat_after_link_reset_is_dropped_in_tail() {
    let lines = sample_lines();
    let wire = packed_blocks(&[&lines[0], &lines[1]]);
    let mut d = duo();
    d.events(Side::A);
    d.b.send_raw(d.sb, &wire[0]).unwrap();
    d.pump();
    assert_eq!(text_of(&d.events(Side::A)), lines[0]);
    // Neuaufbau bei A: Daten können fehlen oder doppelt sein, der Verlauf
    // gilt nicht mehr. Ein wiederholter und ein folgender Block ohne RESET
    // dürfen nicht als (womöglich falscher) Text erscheinen.
    d.a.handle_outputs(d.sa, vec![hamterm_ax25::LinkOutput::Reset]);
    d.pump();
    assert_eq!(state(&d, Side::A), HamtermState::Off);
    d.events(Side::A);
    d.b.send_raw(d.sb, &wire[0]).unwrap();
    d.b.send_raw(d.sb, &wire[1]).unwrap();
    d.b.send_raw(d.sb, b"Klartext\r").unwrap();
    d.run_for(2_000).await;
    let ev = d.events(Side::A);
    assert_eq!(text_of(&ev), "Klartext\n");
    assert!(has_debug(&ev, "nachlaufende Blöcke verworfen"), "{ev:#?}");
    // Ein Block mit RESET (frischer Verlauf) ist im Nachlauf wieder lesbar.
    let mut z = ChatZ::new();
    assert_eq!(z.pack(&[]), Packed::Raw);
    let Packed::Z(payload) = z.pack(lines[2].replace('\n', "\r").as_bytes()) else {
        panic!("nicht gepackt")
    };
    assert_eq!(payload[0] & FLAG_RESET, FLAG_RESET);
    let w = frame::encode(&frame::Block {
        channel: CH_CHAT,
        kind: 1,
        payload,
    })
    .unwrap();
    d.b.send_raw(d.sb, &w).unwrap();
    d.run_for(2_000).await;
    assert_eq!(text_of(&d.events(Side::A)), lines[2]);
}
