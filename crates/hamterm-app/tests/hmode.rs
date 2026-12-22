//! hamterm-Modus zwischen zwei Engines über AXUDP auf 127.0.0.1
//! (eigene Ports 27980–27985) und über eine nachgebildete 1200-Baud-Strecke
//! (27986–28025).

mod common;

use std::time::{Duration, Instant};

use common::{pair_with, payload, radio_pair, Air, Way, P1};
use hamterm_app::{
    Command, CommandReply, Event, HamtermState, TransferDirection, TransferInfo, TransferProtocol,
    TransferState, TxCompression,
};
use hamterm_ax25::Control;

fn active(e: &Event, sid: hamterm_app::SessionId) -> bool {
    matches!(e, Event::Hamterm { id, info } if *id == sid && info.state == HamtermState::Active)
}

#[tokio::test]
async fn mode_over_axudp_chat_both_ways() {
    let mut p = pair_with(27980, true, None, true).await;
    let (sa, sb) = (p.sa, p.sb);
    p.a.until("A im Modus", |e| active(e, sa)).await;
    p.b.until("B im Modus", |e| active(e, sb)).await;

    let r = p.a.cmd(Command::Send {
        session: sa,
        text: "Hallo OM, 73 de OE2WAO\n".into(),
    });
    assert!(matches!(r, Ok(CommandReply::Sent(_))), "{r:?}");
    let mut got = String::new();
    p.b.until("Chat bei B", |e| {
        if let Event::SessionData { id, text, .. } = e {
            if *id == sb {
                got.push_str(text);
            }
        }
        got.contains("73 de OE2WAO\n")
    })
    .await;
    assert_eq!(got, "Hallo OM, 73 de OE2WAO\n");

    let text = format!("{}\n", "Grüße ".repeat(80));
    p.b.cmd(Command::Send {
        session: sb,
        text: text.clone(),
    })
    .unwrap();
    let mut got = String::new();
    p.a.until("Chat bei A", |e| {
        if let Event::SessionData { id, text, .. } = e {
            if *id == sa {
                got.push_str(text);
            }
        }
        got.ends_with('\n')
    })
    .await;
    assert_eq!(got, text);
}

fn transfer_end(e: &Event, sid: hamterm_app::SessionId, dir: TransferDirection) -> bool {
    matches!(e, Event::Transfer { id, transfer }
        if *id == sid && transfer.direction == dir && common::is_end(transfer.state))
}

fn last_transfer(
    ev: &[Event],
    sid: hamterm_app::SessionId,
    dir: TransferDirection,
) -> Option<TransferInfo> {
    ev.iter().rev().find_map(|e| match e {
        Event::Transfer { id, transfer } if *id == sid && transfer.direction == dir => {
            Some(transfer.clone())
        }
        _ => None,
    })
}

fn text(ev: &[Event], sid: hamterm_app::SessionId) -> String {
    ev.iter()
        .filter_map(|e| match e {
            Event::SessionData { id, text, .. } if *id == sid => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn no_garbage(t: &str) -> bool {
    !t.contains('\u{241a}') && !t.contains('\u{fffd}') && !t.contains('\u{ff}')
}

#[tokio::test]
async fn file_and_chat_over_axudp() {
    let mut p = pair_with(27982, true, None, true).await;
    let (sa, sb) = (p.sa, p.sb);
    p.a.until("A im Modus", |e| active(e, sa)).await;
    p.b.until("B im Modus", |e| active(e, sb)).await;
    let da = payload(12 * 1024);
    let db: Vec<u8> = payload(9 * 1024).into_iter().rev().collect();
    let src_a = p.src("von-a.bin", &da);
    let src_b = p.src("von-b.bin", &db);
    let send = |e: &common::Eng, session, path: &std::path::Path| {
        e.cmd(Command::SendFile {
            session,
            path: path.to_path_buf(),
            compression: TxCompression::None,
            protocol: TransferProtocol::Hamterm,
        })
    };
    assert_eq!(send(&p.a, sa, &src_a), Ok(CommandReply::None));
    assert_eq!(send(&p.b, sb, &src_b), Ok(CommandReply::None));
    // Chat in beide Richtungen, während die Dateien laufen.
    let mut ev_a =
        p.a.until("A sendet", |e| {
            matches!(e, Event::Transfer { id, transfer }
                if *id == sa && transfer.state == TransferState::Running)
        })
        .await;
    let r = p.a.cmd(Command::Send {
        session: sa,
        text: "Chat von A\n".into(),
    });
    assert!(matches!(r, Ok(CommandReply::Sent(_))), "{r:?}");
    let r = p.b.cmd(Command::Send {
        session: sb,
        text: "Chat von B\n".into(),
    });
    assert!(matches!(r, Ok(CommandReply::Sent(_))), "{r:?}");
    // Jede Seite: eigenes Senden und Empfang fertig.
    let (mut tx_a, mut rx_a) = (false, false);
    ev_a.extend(
        p.a.until("A fertig", |e| {
            tx_a |= transfer_end(e, sa, TransferDirection::Tx);
            rx_a |= transfer_end(e, sa, TransferDirection::Rx);
            tx_a && rx_a
        })
        .await,
    );
    let (mut tx_b, mut rx_b) = (false, false);
    let ev_b =
        p.b.until("B fertig", |e| {
            tx_b |= transfer_end(e, sb, TransferDirection::Tx);
            rx_b |= transfer_end(e, sb, TransferDirection::Rx);
            tx_b && rx_b
        })
        .await;
    for (ev, sid) in [(&ev_a, sa), (&ev_b, sb)] {
        for dir in [TransferDirection::Tx, TransferDirection::Rx] {
            let t = last_transfer(ev, sid, dir).unwrap();
            assert_eq!(t.state, TransferState::Done, "{t:?}");
            assert_eq!(t.protocol, TransferProtocol::Hamterm);
        }
        assert_eq!(
            last_transfer(ev, sid, TransferDirection::Rx)
                .unwrap()
                .crc_ok,
            Some(true)
        );
    }
    assert_eq!(
        std::fs::read(p.dl_b().join("von-a.bin")).unwrap(),
        da,
        "A → B"
    );
    assert_eq!(
        std::fs::read(p.tmp.path().join("dl-a").join("von-b.bin")).unwrap(),
        db,
        "B → A"
    );
    let (ta, tb) = (text(&ev_a, sa), text(&ev_b, sb));
    assert!(ta.contains("Chat von B\n"), "{ta:?}");
    assert!(tb.contains("Chat von A\n"), "{tb:?}");
    assert!(no_garbage(&ta) && no_garbage(&tb), "{ta:?} / {tb:?}");
}

/// Standard-Einstellungen: klassisches Senden gleich nach dem Verbinden
/// (Absprache läuft evtl. noch) endet sauber abgelehnt oder als normale
/// Übertragung – nie mit Datenmüll im Terminal oder hängend.
#[tokio::test]
async fn classic_send_right_after_connect_is_clean() {
    let mut p = pair_with(27984, true, None, true).await;
    let (sa, sb) = (p.sa, p.sb);
    let data = payload(4 * 1024);
    let src = p.src("klassisch.bin", &data);
    let r = p.a.cmd(Command::SendFile {
        session: sa,
        path: src,
        compression: TxCompression::Huffman,
        protocol: TransferProtocol::AutoBin,
    });
    match r {
        Err(e) => {
            assert!(
                e == hamterm_app::MSG_MODE_WAIT || e == hamterm_app::MSG_MODE_ONLY_HAMTERM,
                "{e}"
            );
            let ev = p.a.collect_for(std::time::Duration::from_secs(2)).await;
            assert!(!ev.iter().any(|e| matches!(e, Event::Transfer { .. })));
        }
        Ok(r) => {
            assert_eq!(r, CommandReply::None);
            let ev_b = p.b.until_end("Ende B", sb).await;
            let ev_a = p.a.until_end("Ende A", sa).await;
            let tb = last_transfer(&ev_b, sb, TransferDirection::Rx).unwrap();
            assert_eq!(tb.state, TransferState::Done, "{tb:?}");
            assert_eq!(tb.crc_ok, Some(true));
            let ta = last_transfer(&ev_a, sa, TransferDirection::Tx).unwrap();
            assert_eq!(ta.state, TransferState::Done, "{ta:?}");
            assert_eq!(std::fs::read(p.dl_b().join("klassisch.bin")).unwrap(), data);
            let (xa, xb) = (text(&ev_a, sa), text(&ev_b, sb));
            assert!(no_garbage(&xa) && no_garbage(&xb), "{xa:?} / {xb:?}");
        }
    }
    // Die Sitzung bleibt benutzbar.
    let r = p.a.cmd(Command::Send {
        session: sa,
        text: "noch da\n".into(),
    });
    assert!(matches!(r, Ok(CommandReply::Sent(_))), "{r:?}");
    let mut got = String::new();
    p.b.until("Text bei B", |e| {
        if let Event::SessionData { id, text, .. } = e {
            if *id == sb {
                got.push_str(text);
            }
        }
        got.contains("noch da\n")
    })
    .await;
}

// ---------------------------------------------------------------------------
// Nachgebildete Funkstrecke 1200 Baud (`common::radio_pair`, Ports
// 27986–28005): echte UDP-Sockets, Echtzeit, je Richtung nacheinander mit
// `len × 8 / 1200` s Sendedauer, Verlust mit festem Seed.

const RADIO_WAIT: Duration = Duration::from_secs(60);
const FILE_WAIT: Duration = Duration::from_secs(150);

/// N(S) und Info-Feld der I-Frames einer Richtung (auch verlorene).
fn iframes(air: &[Air], way: Way) -> Vec<(u8, Vec<u8>)> {
    air.iter()
        .filter(|a| a.way == way)
        .filter_map(|a| {
            let f = a.frame()?;
            match f.control {
                Control::I { ns, .. } => Some((ns, f.info)),
                _ => None,
            }
        })
        .collect()
}

/// Wiederholte I-Frames einer Richtung (gleiche N(S) und gleicher Inhalt
/// wie ein früheres).
fn repeats(air: &[Air], way: Way) -> usize {
    let all = iframes(air, way);
    all.iter()
        .enumerate()
        .filter(|(i, f)| all[..*i].contains(f))
        .count()
}

async fn both_active(p: &mut common::Pair) {
    let (sa, sb) = (p.sa, p.sb);
    p.a.until_within("A im Modus", RADIO_WAIT, |e| active(e, sa))
        .await;
    p.b.until_within("B im Modus", RADIO_WAIT, |e| active(e, sb))
        .await;
}

fn send_file(p: &common::Pair, path: std::path::PathBuf) {
    let r = p.a.cmd(Command::SendFile {
        session: p.sa,
        path,
        compression: TxCompression::None,
        protocol: TransferProtocol::Hamterm,
    });
    assert_eq!(r, Ok(CommandReply::None));
}

fn chat(e: &common::Eng, session: hamterm_app::SessionId, text: &str) {
    let r = e.cmd(Command::Send {
        session,
        text: text.into(),
    });
    assert!(matches!(r, Ok(CommandReply::Sent(_))), "{r:?}");
}

#[tokio::test]
async fn radio_1200_mode_and_budget() {
    let t0 = Instant::now();
    let mut p = radio_pair(27986, 1200, 0, 1).await;
    both_active(&mut p).await;
    let took = t0.elapsed();
    let radio = p.radio.as_ref().unwrap();
    // Zeitpunkt, an dem beide Seiten im Modus sind (Zeit der Strecke).
    let active_at = radio.now();
    let air = radio.air();
    for way in [Way::AtoB, Way::BtoA] {
        // Alle I-Frames dieser Richtung bis „beide aktiv“; das erste ist
        // die Kennzeile, sie zählt nicht zum Budget.
        let sent: Vec<Vec<u8>> = air
            .iter()
            .filter(|a| a.way == way && a.sent <= active_at)
            .filter_map(|a| {
                let f = a.frame()?;
                matches!(f.control, Control::I { .. }).then_some(f.info)
            })
            .collect();
        let (id_line, budget) = sent.split_first().expect("keine Kennzeile");
        assert!(
            id_line.starts_with(b"[hamterm-") && id_line.ends_with(b"]\r"),
            "{way:?}: erstes I-Frame ist keine Kennzeile: {id_line:?}"
        );
        let bytes: usize = budget.iter().map(Vec::len).sum();
        let shown: Vec<String> = budget
            .iter()
            .map(|i| String::from_utf8_lossy(i).into_owned())
            .collect();
        eprintln!(
            "{way:?}: nach der Kennzeile {} I-Frames, {bytes} Byte bis beide aktiv \
             (Modus aktiv nach {took:?}): {shown:?}",
            budget.len()
        );
        assert!(
            !budget.is_empty() && budget.len() <= 2,
            "{way:?}: {shown:?}"
        );
        assert!(bytes <= 200, "{way:?}: {bytes} Byte");
        assert_eq!(repeats(&air, way), 0, "{way:?}: unnötige Wiederholungen");
    }
}

#[tokio::test]
async fn radio_1200_chat_during_file_is_prompt() {
    chat_during_file(27990, common::radio_link_params(), false).await;
}

/// Mit `LinkParams::default()` (T1 Start 3 s, Mindestwert 1 s): Das
/// Laufzeit-Modell (Vorgabe-Steigung 1200 Baud, Karn mit Backoff) hält T1
/// passend zur Sendezeit voller Pakete, keine unnötigen Wiederholungen
/// (vor 5b: 32, siehe docs/bekannte-einschraenkungen.md).
#[tokio::test]
async fn radio_1200_default_timers_retries() {
    chat_during_file(27998, hamterm_ax25::LinkParams::default(), false).await;
}

/// Wie `radio_1200_default_timers_retries` auf einem Simplex-Kanal (beide
/// Richtungen teilen sich die Strecke, Bestätigungen erst nach dem Schub).
#[tokio::test]
async fn radio_1200_default_timers_half_duplex() {
    chat_during_file(28002, hamterm_ax25::LinkParams::default(), true).await;
}

/// 8-KB-Datei A → B, mittendrin Chat: Chat ≤ 8 s, Datei danach vollständig,
/// auf der verlustfreien Strecke höchstens eine Wiederholung (Last, siehe unten).
async fn chat_during_file(base: u16, link: hamterm_ax25::LinkParams, half_duplex: bool) {
    let t0 = Instant::now();
    let mut p = common::radio_pair_duplex(base, 1200, 0, 2, link, half_duplex).await;
    let (sa, sb) = (p.sa, p.sb);
    both_active(&mut p).await;
    let data = payload(8 * 1024);
    let src = p.src("funk.bin", &data);
    send_file(&p, src);
    // Datei läuft und hat schon Blöcke unterwegs (Fenster voll).
    let mut ev_b =
        p.b.until_within("B empfängt Daten", RADIO_WAIT, |e| {
            matches!(e, Event::Transfer { id, transfer }
            if *id == sb && transfer.direction == TransferDirection::Rx && transfer.done > 0)
        })
        .await;
    let msg = "Chat mitten in der Datei\n";
    chat(&p.a, sa, msg);
    let sent = Instant::now();
    let mut got = String::new();
    ev_b.extend(
        p.b.until_within("Chat bei B", RADIO_WAIT, |e| {
            if let Event::SessionData { id, text, .. } = e {
                if *id == sb {
                    got.push_str(text);
                }
            }
            got.contains(msg)
        })
        .await,
    );
    let latency = sent.elapsed();
    eprintln!("Chat-Laufzeit während der Datei: {latency:?}");
    assert!(latency <= Duration::from_secs(8), "Chat nach {latency:?}");
    assert_eq!(got, msg);
    // Der Chat hat die Datei überholt.
    let done = last_transfer(&ev_b, sb, TransferDirection::Rx).unwrap();
    assert!(
        done.done < data.len() as u64,
        "Datei schon fertig: {done:?}"
    );
    ev_b.extend(
        p.b.until_within("Ende B", FILE_WAIT, |e| {
            transfer_end(e, sb, TransferDirection::Rx)
        })
        .await,
    );
    let ev_a =
        p.a.until_within("Ende A", FILE_WAIT, |e| {
            transfer_end(e, sa, TransferDirection::Tx)
        })
        .await;
    let tb = last_transfer(&ev_b, sb, TransferDirection::Rx).unwrap();
    assert_eq!(tb.state, TransferState::Done, "{tb:?}");
    assert_eq!(tb.crc_ok, Some(true));
    let ta = last_transfer(&ev_a, sa, TransferDirection::Tx).unwrap();
    assert_eq!(ta.state, TransferState::Done, "{ta:?}");
    assert_eq!(std::fs::read(p.dl_b().join("funk.bin")).unwrap(), data);
    assert!(no_garbage(&text(&ev_b, sb)));
    let air = p.radio.as_ref().unwrap().air();
    let (ra, rb) = (repeats(&air, Way::AtoB), repeats(&air, Way::BtoA));
    eprintln!(
        "8 KB über 1200 Bd (Simplex: {half_duplex}): gesamt {:?}, {} Pakete, Wiederholungen A→B {ra}, B→A {rb}",
        t0.elapsed(),
        air.len()
    );
    // Höchstens eine Wiederholung insgesamt: Die Strecke läuft in Echtzeit
    // über UDP, und bei voller Last paralleler Testläufe (`cargo test
    // --workspace`) kommt eine Bestätigung gelegentlich knapp nach T1
    // (beobachtet: genau eine Wiederholung A→B). Eine zweite Wiederholung
    // lässt den Test weiterhin scheitern; ein zu knapper T1 wiederholte
    // laufend (vor 5b: 32).
    assert!(ra + rb <= 1, "unnötige Wiederholungen: A→B {ra}, B→A {rb}");
}

#[tokio::test]
async fn radio_1200_lossy_file_completes() {
    let t0 = Instant::now();
    let mut p = radio_pair(27994, 1200, 10, 0x2A01_1200).await;
    let (sa, sb) = (p.sa, p.sb);
    both_active(&mut p).await;
    let data = payload(4 * 1024);
    let src = p.src("verlust.bin", &data);
    send_file(&p, src);
    p.a.until_within("A sendet", RADIO_WAIT, |e| {
        matches!(e, Event::Transfer { id, transfer }
            if *id == sa && transfer.state == TransferState::Running)
    })
    .await;
    let (to_b, to_a) = ("Chat A an B, 73\n", "Chat B an A, 73\n");
    chat(&p.a, sa, to_b);
    chat(&p.b, sb, to_a);
    // Je Seite: Chat der Gegenseite und Ende der Datei.
    let mut text_b = String::new();
    let mut end_b = None;
    p.b.until_within("B: Chat und Datei", FILE_WAIT, |e| {
        if let Event::SessionData { id, text, .. } = e {
            if *id == sb {
                text_b.push_str(text);
            }
        }
        if transfer_end(e, sb, TransferDirection::Rx) {
            if let Event::Transfer { transfer, .. } = e {
                end_b = Some(transfer.clone());
            }
        }
        end_b.is_some() && text_b.contains(to_b)
    })
    .await;
    let mut text_a = String::new();
    let mut end_a = None;
    p.a.until_within("A: Chat und Datei", FILE_WAIT, |e| {
        if let Event::SessionData { id, text, .. } = e {
            if *id == sa {
                text_a.push_str(text);
            }
        }
        if transfer_end(e, sa, TransferDirection::Tx) {
            if let Event::Transfer { transfer, .. } = e {
                end_a = Some(transfer.clone());
            }
        }
        end_a.is_some() && text_a.contains(to_a)
    })
    .await;
    let tb = end_b.unwrap();
    assert_eq!(tb.state, TransferState::Done, "{tb:?}");
    assert_eq!(tb.crc_ok, Some(true));
    assert_eq!(end_a.unwrap().state, TransferState::Done);
    assert_eq!(std::fs::read(p.dl_b().join("verlust.bin")).unwrap(), data);
    assert_eq!(text_b, to_b, "Chat bei B");
    assert_eq!(text_a, to_a, "Chat bei A");
    let air = p.radio.as_ref().unwrap().air();
    let lost = air.iter().filter(|a| a.lost).count();
    eprintln!(
        "4 KB über 1200 Bd mit 10 % Verlust: gesamt {:?}, {lost} von {} Paketen verloren, \
         Wiederholungen A→B {}, B→A {}",
        t0.elapsed(),
        air.len(),
        repeats(&air, Way::AtoB),
        repeats(&air, Way::BtoA)
    );
    assert!(lost > 0, "Seed ohne Verlust");
}

// --- Phase 5b auf der nachgebildeten Funkstrecke (Ports 28010–28025) ---

/// Summe der I-Frame-Info-Bytes einer Richtung, gesendet ab `since`
/// (Zeit der Strecke), auch verlorene.
fn info_bytes_since(air: &[Air], way: Way, since: Duration) -> usize {
    air.iter()
        .filter(|a| a.way == way && a.sent >= since)
        .filter_map(|a| {
            let f = a.frame()?;
            matches!(f.control, Control::I { .. }).then_some(f.info.len())
        })
        .sum()
}

/// 40-Zeichen-Chat: im Modus Version 2 (Chat-Art 1, Wörterbuch hzc1) gegen
/// dieselbe Nachricht mit //COMP (Huffman) ohne Modus.
#[tokio::test]
async fn radio_chat_compressed_smaller_than_comp() {
    let msg = "Hallo Mike, danke fuer das QSO, 73 Tom!
";
    assert_eq!(msg.len(), 40);

    // Modus Version 2.
    let t0 = Instant::now();
    let mut p = radio_pair(28010, 1200, 0, 3).await;
    both_active(&mut p).await;
    let (sa, sb) = (p.sa, p.sb);
    let mark = p.radio.as_ref().unwrap().now();
    chat(&p.a, sa, msg);
    let mut got = String::new();
    p.b.until_within("Chat bei B (Modus)", RADIO_WAIT, |e| {
        if let Event::SessionData { id, text, .. } = e {
            if *id == sb {
                got.push_str(text);
            }
        }
        got.contains(msg)
    })
    .await;
    assert_eq!(got, msg);
    let v2 = info_bytes_since(&p.radio.as_ref().unwrap().air(), Way::AtoB, mark);
    let took_v2 = t0.elapsed();
    drop(p);

    // Ohne Modus, //COMP an.
    let t0 = Instant::now();
    let mut p =
        common::radio_pair_mode(28014, 1200, 0, 4, common::radio_link_params(), false, false).await;
    let (sa, sb) = (p.sa, p.sb);
    assert_eq!(
        p.a.cmd(Command::SetCompression {
            session: sa,
            on: true
        }),
        Ok(CommandReply::None)
    );
    p.a.until_within(
        "//COMP A",
        RADIO_WAIT,
        |e| matches!(e, Event::Compression { id, on: true, .. } if *id == sa),
    )
    .await;
    p.b.until_within(
        "//COMP B",
        RADIO_WAIT,
        |e| matches!(e, Event::Compression { id, on: true, .. } if *id == sb),
    )
    .await;
    let mark = p.radio.as_ref().unwrap().now();
    chat(&p.a, sa, msg);
    let mut got = String::new();
    p.b.until_within("Chat bei B (//COMP)", RADIO_WAIT, |e| {
        if let Event::SessionData { id, text, .. } = e {
            if *id == sb {
                got.push_str(text);
            }
        }
        got.contains(msg)
    })
    .await;
    assert_eq!(got, msg);
    let comp = info_bytes_since(&p.radio.as_ref().unwrap().air(), Way::AtoB, mark);
    eprintln!(
        "40-Zeichen-Chat auf Funk (I-Frame-Info A→B): roh 40, //COMP {comp} Byte, \
         Modus v2 {v2} Byte (Laufzeiten {took_v2:?} / {:?})",
        t0.elapsed()
    );
    assert!(v2 < comp, "v2 {v2} Byte, //COMP {comp} Byte");
    assert!(v2 < 40, "v2 {v2} Byte nicht kleiner als roh");
}

/// Textähnliche, mäßig komprimierbare Daten (feste Wortfolge).
fn text_payload(len: usize) -> Vec<u8> {
    const WORDS: [&str; 24] = [
        "Rufzeichen",
        "Locator",
        "Antenne",
        "Dipol",
        "Sendeleistung",
        "Ausbreitung",
        "Relais",
        "Mailbox",
        "Digipeater",
        "Frequenz",
        "Wetter",
        "Test",
        "Bericht",
        "Station",
        "Funk",
        "Netz",
        "Knoten",
        "Betrieb",
        "Treffen",
        "Feldtag",
        "Kontakt",
        "Antwort",
        "Grüße",
        "QSL",
    ];
    let mut x: u32 = 0x00C0_FFEE;
    let mut out = String::new();
    while out.len() < len {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        out.push_str(WORDS[(x >> 24) as usize % WORDS.len()]);
        out.push(if (x >> 8).is_multiple_of(9) {
            '\n'
        } else {
            ' '
        });
        if (x >> 4).is_multiple_of(5) {
            out.push_str(&format!("{} ", (x >> 12) % 1000));
        }
    }
    let mut end = len;
    while !out.is_char_boundary(end) {
        end -= 1;
    }
    out.truncate(end);
    out.into_bytes()
}

/// Strom auf Funk: raw-Deflate, wenn er spürbar schrumpft (wie `pick_stream`).
fn stream_len(data: &[u8]) -> usize {
    use std::io::Write;
    let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::new(6));
    e.write_all(data).unwrap();
    let z = e.finish().unwrap();
    if z.len() * 10 <= data.len() * 9 {
        z.len()
    } else {
        data.len()
    }
}

/// 16-KB-Textdatei, nach etwa der Hälfte trennt A; neu verbinden, dieselbe
/// Datei noch einmal senden: nur der Rest geht auf Funk, die Datei stimmt.
#[tokio::test]
async fn radio_resume_after_disconnect() {
    let t0 = Instant::now();
    let mut p = radio_pair(28018, 1200, 0, 5).await;
    both_active(&mut p).await;
    let data = text_payload(16 * 1024);
    let full = stream_len(&data);
    let src = p.src("fortsetzen.txt", &data);
    let (sa, sb) = (p.sa, p.sb);
    send_file(&p, src.clone());
    // Etwa die Hälfte angekommen, dann sanft trennen (A).
    p.b.until_within("B zur Hälfte", FILE_WAIT, |e| {
        matches!(e, Event::Transfer { id, transfer }
            if *id == sb && transfer.direction == TransferDirection::Rx
                && transfer.size > 0 && transfer.done * 2 >= transfer.size)
    })
    .await;
    assert_eq!(
        p.a.cmd(Command::Disconnect { session: sa }),
        Ok(CommandReply::None)
    );
    let ev_b =
        p.b.until_within("B Übertragung gescheitert", RADIO_WAIT, |e| {
            transfer_end(e, sb, TransferDirection::Rx)
        })
        .await;
    let tb = last_transfer(&ev_b, sb, TransferDirection::Rx).unwrap();
    assert_eq!(tb.state, TransferState::Failed, "{tb:?}");
    let part = p.dl_b().join("fortsetzen.txt.part");
    let have = std::fs::metadata(&part).expect("Teildatei fehlt").len();
    assert!(!p.dl_b().join("fortsetzen.txt").exists());
    let phase1 = info_bytes_since(&p.radio.as_ref().unwrap().air(), Way::AtoB, Duration::ZERO);
    eprintln!(
        "Teildatei {have} Byte von Strom {full} Byte; Phase 1: {phase1} Byte A→B, {:?}",
        t0.elapsed()
    );

    // Neue Verbindung, gleiche Datei noch einmal.
    p.a.until_within("A getrennt", RADIO_WAIT, |e| {
        matches!(e, Event::SessionState { id, state: hamterm_ax25::LinkState::Disconnected, .. } if *id == sa)
    })
    .await;
    let reconnect_at = p.radio.as_ref().unwrap().now();
    let sa = match p.a.cmd(Command::Connect {
        port: P1,
        profile: 1,
        remote: "OE5DXL".into(),
        via: vec![],
    }) {
        Ok(CommandReply::Session(id)) => id,
        r => panic!("{r:?}"),
    };
    let ev =
        p.b.until_within("B neue Sitzung", RADIO_WAIT, |e| {
            matches!(e, Event::SessionOpened { .. })
        })
        .await;
    let sb = match ev.last() {
        Some(Event::SessionOpened { id, .. }) => *id,
        _ => unreachable!(),
    };
    p.a.until_within("A im Modus", RADIO_WAIT, |e| active(e, sa))
        .await;
    p.b.until_within("B im Modus", RADIO_WAIT, |e| active(e, sb))
        .await;
    let r = p.a.cmd(Command::SendFile {
        session: sa,
        path: src,
        compression: TxCompression::None,
        protocol: TransferProtocol::Hamterm,
    });
    assert_eq!(r, Ok(CommandReply::None));
    let ev_b =
        p.b.until_within("Ende B", FILE_WAIT, |e| {
            transfer_end(e, sb, TransferDirection::Rx)
        })
        .await;
    let tb = last_transfer(&ev_b, sb, TransferDirection::Rx).unwrap();
    assert_eq!(tb.state, TransferState::Done, "{tb:?}");
    assert_eq!(tb.crc_ok, Some(true));
    assert_eq!(
        std::fs::read(p.dl_b().join("fortsetzen.txt")).unwrap(),
        data
    );
    assert!(!part.exists(), "Teildatei bleibt liegen");
    let air = p.radio.as_ref().unwrap().air();
    let phase2 = info_bytes_since(&air, Way::AtoB, reconnect_at);
    eprintln!(
        "Fortsetzen: Strom {full} Byte, Phase 2 (inkl. Verbindung/Modus/Kennzeile) {phase2} Byte \
         A→B = {} % des Stroms; gesamt {:?}",
        phase2 * 100 / full,
        t0.elapsed()
    );
    assert!(
        phase2 * 100 < full * 70,
        "Phase 2: {phase2} Byte, Strom {full} Byte"
    );
}

/// Aufbereitetes Bild (640 px) mit 10 % Verlust: vollständig, Prüfsumme stimmt.
#[tokio::test]
async fn radio_image_progressive() {
    use sha2::{Digest, Sha256};
    let t0 = Instant::now();
    let mut p = radio_pair(28022, 1200, 10, 0x2B05_0001).await;
    both_active(&mut p).await;
    let (sa, sb) = (p.sa, p.sb);
    // Quellbild 1600 x 1200: Verlauf mit etwas Rauschen.
    let mut x: u32 = 7;
    let img = image::RgbImage::from_fn(1600, 1200, |px, py| {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let n = (x >> 28) as u8;
        image::Rgb([
            (px / 7) as u8 ^ n,
            (py / 5) as u8,
            ((px + py) / 11) as u8 ^ n,
        ])
    });
    let src = p.tmp.path().join("src").join("quelle.png");
    std::fs::create_dir_all(src.parent().unwrap()).unwrap();
    img.save(&src).unwrap();
    let out = p.tmp.path().join("prep");
    std::fs::create_dir_all(&out).unwrap();
    let prep = hamterm_app::transfer::image::prepare(&src, Some(640), 70, &out).unwrap();
    let bytes = std::fs::read(&prep.path).unwrap();
    assert_eq!((prep.width, prep.height), (640, 480));
    let want: [u8; 32] = Sha256::digest(&bytes).into();
    let name = prep
        .path
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let r = p.a.cmd(Command::SendFile {
        session: sa,
        path: prep.path.clone(),
        compression: TxCompression::None,
        protocol: TransferProtocol::Hamterm,
    });
    assert_eq!(r, Ok(CommandReply::None));
    let ev_b =
        p.b.until_within("Ende B", Duration::from_secs(600), |e| {
            transfer_end(e, sb, TransferDirection::Rx)
        })
        .await;
    let tb = last_transfer(&ev_b, sb, TransferDirection::Rx).unwrap();
    assert_eq!(tb.state, TransferState::Done, "{tb:?}");
    assert_eq!(tb.crc_ok, Some(true));
    let got = std::fs::read(p.dl_b().join(&name)).unwrap();
    assert_eq!(got.len(), bytes.len());
    let have: [u8; 32] = Sha256::digest(&got).into();
    assert_eq!(have, want);
    let air = p.radio.as_ref().unwrap().air();
    let lost = air.iter().filter(|a| a.lost).count();
    eprintln!(
        "Bild 640x480: {} Byte JPEG; gesamt {:?}, {lost} von {} Paketen verloren, \
         Wiederholungen A→B {}, B→A {}",
        bytes.len(),
        t0.elapsed(),
        air.len(),
        repeats(&air, Way::AtoB),
        repeats(&air, Way::BtoA)
    );
    assert!(lost > 0, "Seed ohne Verlust");
}

// --- Phase 5c auf der nachgebildeten Funkstrecke (Ports 28030–28041) ---

/// Beide Seiten im Modus mit Stationsschlüsseln und abgeschlossenem
/// Handshake (`security` gemeldet).
fn secured(e: &Event, sid: hamterm_app::SessionId) -> bool {
    matches!(e, Event::Hamterm { id, info }
        if *id == sid && info.state == HamtermState::Active && info.security.is_some())
}

async fn both_secured(p: &mut common::Pair) {
    let (sa, sb) = (p.sa, p.sb);
    p.a.until_within("A authentisiert", FILE_WAIT, |e| secured(e, sa))
        .await;
    p.b.until_within("B authentisiert", FILE_WAIT, |e| secured(e, sb))
        .await;
}

/// Alle I-Frames einer Richtung (Info-Felder), ohne die Kennzeile.
fn budget_frames(air: &[Air], way: Way) -> Vec<Vec<u8>> {
    let sent: Vec<Vec<u8>> = air
        .iter()
        .filter(|a| a.way == way)
        .filter_map(|a| {
            let f = a.frame()?;
            matches!(f.control, Control::I { .. }).then_some(f.info)
        })
        .collect();
    let (id_line, rest) = sent.split_first().expect("keine Kennzeile");
    assert!(id_line.starts_with(b"[hamterm-"), "{way:?}: {id_line:?}");
    rest.to_vec()
}

/// Version 3, erster Kontakt (6-stellige Rufzeichen, keine KEYCHANGE):
/// Absprache + Schlüsselaustausch + Authentisierung je Richtung höchstens
/// 2 Pakete und 167 Byte (A→B) bzw. 180 Byte (B→A), Protokoll 9.9.
#[tokio::test]
async fn radio_v3_handshake_budget() {
    let t0 = Instant::now();
    let mut p = common::radio_pair_sec(
        28030,
        1200,
        0,
        5,
        common::radio_link_params(),
        (true, true),
        false,
    )
    .await;
    both_secured(&mut p).await;
    let (sa, sb) = (p.sa, p.sb);
    // Nachlauf (CONFIRM, Bestätigungen) abwarten.
    p.a.collect_for(Duration::from_secs(8)).await;
    let took = t0.elapsed();
    let radio = p.radio.as_ref().unwrap();
    let air = radio.air();
    let limits = [(Way::AtoB, 167usize), (Way::BtoA, 180usize)];
    for (way, limit) in limits {
        let frames = budget_frames(&air, way);
        let bytes: usize = frames.iter().map(Vec::len).sum();
        eprintln!(
            "v3 {way:?}: {} I-Frames, {bytes} Byte (Grenze {limit}), Gesamtdauer {took:?}",
            frames.len()
        );
        assert!(
            !frames.is_empty() && frames.len() <= 2,
            "{way:?}: {} Pakete",
            frames.len()
        );
        assert!(bytes <= limit, "{way:?}: {bytes} Byte > {limit}");
        assert_eq!(repeats(&air, way), 0, "{way:?}: Wiederholungen");
    }

    // Chat mit Prüfzeichen: 40 Zeichen dürfen nicht größer werden als roh.
    let msg = "Hallo Mike, danke fuer das QSO, 73 Tom!\n";
    assert_eq!(msg.len(), 40);
    let mark = radio.now();
    chat(&p.a, sa, msg);
    let mut got = String::new();
    let mut unverified = false;
    p.b.until_within("Chat bei B", RADIO_WAIT, |e| {
        if let Event::SessionData {
            id,
            text,
            unverified: u,
            ..
        } = e
        {
            if *id == sb {
                got.push_str(text);
                unverified |= *u;
            }
        }
        got.contains(msg)
    })
    .await;
    assert_eq!(got, msg);
    assert!(!unverified, "Chat bei B als unbestätigt markiert");
    let signed = info_bytes_since(&p.radio.as_ref().unwrap().air(), Way::AtoB, mark);
    eprintln!("v3 40-Zeichen-Chat A→B mit Prüfzeichen: {signed} Byte (roh 40)");
    assert!(signed <= 40, "{signed} Byte mit Prüfzeichen");
}

/// Gegenstelle ohne Schlüssel (Version 2, wie 5b): keine Signatur, Absprache
/// und Chat unverändert, Budget wie in 5b.
#[tokio::test]
async fn radio_v2_peer_unchanged() {
    let mut p = common::radio_pair_sec(
        28034,
        1200,
        0,
        6,
        common::radio_link_params(),
        (true, false),
        false,
    )
    .await;
    let (sa, sb) = (p.sa, p.sb);
    let mut ev_a =
        p.a.until_within("A im Modus", RADIO_WAIT, |e| active(e, sa))
            .await;
    let mut ev_b =
        p.b.until_within("B im Modus", RADIO_WAIT, |e| active(e, sb))
            .await;
    ev_a.extend(p.a.collect_for(Duration::from_secs(5)).await);
    ev_b.extend(p.b.collect_for(Duration::from_millis(100)).await);
    let air = p.radio.as_ref().unwrap().air();
    for way in [Way::AtoB, Way::BtoA] {
        let frames = budget_frames(&air, way);
        let bytes: usize = frames.iter().map(Vec::len).sum();
        eprintln!(
            "v2-Gegenstelle {way:?}: {} I-Frames, {bytes} Byte",
            frames.len()
        );
        assert!(!frames.is_empty() && frames.len() <= 2, "{way:?}");
        assert!(bytes <= 200, "{way:?}: {bytes} Byte");
        assert_eq!(repeats(&air, way), 0);
    }
    // Chat funktioniert, ohne Signatur und ohne Markierung.
    let msg = "Hallo, 73 de OE2WAO\n";
    chat(&p.a, sa, msg);
    let mut got = String::new();
    p.b.until_within("Chat bei B", RADIO_WAIT, |e| {
        if let Event::SessionData {
            id,
            text,
            unverified,
            ..
        } = e
        {
            if *id == sb {
                assert!(!*unverified);
                got.push_str(text);
            }
        }
        got.contains(msg)
    })
    .await;
    // Zustände beider Seiten: Version 2, nie Sicherheitsangaben.
    ev_b.extend(p.b.collect_for(Duration::from_millis(100)).await);
    for (name, evs, sid) in [("A", &ev_a, sa), ("B", &ev_b, sb)] {
        let infos: Vec<_> = evs
            .iter()
            .filter_map(|e| match e {
                Event::Hamterm { id, info } if *id == sid => Some(info),
                _ => None,
            })
            .collect();
        assert!(!infos.is_empty(), "{name}: keine Zustandsmeldung gesehen");
        let last = infos.last().unwrap();
        assert_eq!(last.state, HamtermState::Active, "{name}");
        assert_eq!(last.protocol, 2, "{name}");
        for i in &infos {
            assert!(i.security.is_none() && !i.authenticating, "{name}: {i:?}");
        }
        eprintln!(
            "v2-Gegenstelle {name}: {} Zustandsmeldungen geprüft",
            infos.len()
        );
    }
}

/// Verschlüsselter Chat und 8-KB-Datei über 1200 Baud mit 10 % Verlust:
/// kommt richtig an, im Funkverkehr steht kein Klartext der Datei.
#[tokio::test]
async fn radio_encrypted_chat_and_file_with_loss() {
    let t0 = Instant::now();
    let mut p = common::radio_pair_sec(
        28038,
        1200,
        10,
        0x5C01_1200,
        common::radio_link_params(),
        (true, true),
        true,
    )
    .await;
    both_secured(&mut p).await;
    let (sa, sb) = (p.sa, p.sb);
    let t_hs = t0.elapsed();
    // A fragt an, B nimmt an.
    assert_eq!(
        p.a.cmd(Command::EncryptionRequest {
            session: sa,
            group: None
        }),
        Ok(CommandReply::None)
    );
    p.b.until_within("B: Anfrage", FILE_WAIT, |e| {
        matches!(e, Event::Hamterm { id, info } if *id == sb
            && info.security.as_ref().is_some_and(|s| s.enc_request.is_some()))
    })
    .await;
    assert_eq!(
        p.b.cmd(Command::EncryptionAnswer {
            session: sb,
            accept: true
        }),
        Ok(CommandReply::None)
    );
    for (eng, sid, name) in [(&mut p.a, sa, "A"), (&mut p.b, sb, "B")] {
        eng.until_within(&format!("{name}: verschlüsselt"), FILE_WAIT, |e| {
            matches!(e, Event::Hamterm { id, info } if *id == sid
                && info.security.as_ref().is_some_and(|s| s.encryption.is_some()))
        })
        .await;
    }
    let t_enc = t0.elapsed();

    let data = payload(8 * 1024);
    let src = p.src("geheim.bin", &data);
    send_file(&p, src);
    let (to_b, to_a) = (
        "Streng geheimer Chat A an B, 73\n",
        "Streng geheim B an A, 73\n",
    );
    chat(&p.a, sa, to_b);
    chat(&p.b, sb, to_a);
    let big = Duration::from_secs(400);
    let mut text_b = String::new();
    let mut unverified = false;
    let mut end_b = None;
    p.b.until_within("B: Chat und Datei", big, |e| {
        if let Event::SessionData {
            id,
            text,
            unverified: u,
            ..
        } = e
        {
            if *id == sb {
                text_b.push_str(text);
                unverified |= *u;
            }
        }
        if transfer_end(e, sb, TransferDirection::Rx) {
            if let Event::Transfer { transfer, .. } = e {
                end_b = Some(transfer.clone());
            }
        }
        end_b.is_some() && text_b.contains(to_b)
    })
    .await;
    let mut text_a = String::new();
    let mut end_a = None;
    p.a.until_within("A: Chat und Datei", big, |e| {
        if let Event::SessionData { id, text, .. } = e {
            if *id == sa {
                text_a.push_str(text);
            }
        }
        if transfer_end(e, sa, TransferDirection::Tx) {
            if let Event::Transfer { transfer, .. } = e {
                end_a = Some(transfer.clone());
            }
        }
        end_a.is_some() && text_a.contains(to_a)
    })
    .await;
    let tb = end_b.unwrap();
    assert_eq!(tb.state, TransferState::Done, "{tb:?}");
    assert_eq!(tb.crc_ok, Some(true));
    assert_eq!(end_a.unwrap().state, TransferState::Done);
    assert_eq!(std::fs::read(p.dl_b().join("geheim.bin")).unwrap(), data);
    assert_eq!(text_b, to_b);
    assert_eq!(text_a, to_a);
    assert!(!unverified, "verschlüsselter Chat als unbestätigt markiert");

    // Kein Klartext der Datei im Funkverkehr (feste Zufallsfolge aus der Mitte).
    let air = p.radio.as_ref().unwrap().air();
    let needle = &data[4000..4032];
    let leaked = air
        .iter()
        .any(|a| a.data.windows(needle.len()).any(|w| w == needle));
    assert!(!leaked, "Dateiinhalt im Klartext auf der Strecke");
    let lost = air.iter().filter(|a| a.lost).count();
    eprintln!(
        "verschlüsselt, 10 % Verlust: Handshake nach {t_hs:?}, Verschlüsselung nach {t_enc:?}, \
         gesamt {:?}, {lost} von {} Paketen verloren, Wiederholungen A→B {}, B→A {}",
        t0.elapsed(),
        air.len(),
        repeats(&air, Way::AtoB),
        repeats(&air, Way::BtoA)
    );
    assert!(lost > 0, "Seed ohne Verlust");
}

// --- Mehrere Rufzeichen (Port 28050–28051) ---

/// Zwei Rufzeichen derselben Station: Eine Verbindung an OE2XKL signiert
/// mit dem Schlüssel von OE2XKL. Die Gegenstelle speichert ihn unter OE2XKL,
/// nicht den von OE2WAO.
#[tokio::test]
async fn hmode_signs_with_session_calls_key() {
    let (mut p, wao, xkl) = common::pair_two_calls(28050, "OE2XKL").await;
    let sa = p.sa;
    let hex = |k: &[u8; 32]| k.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let ev =
        p.a.until_within("A authentisiert", FILE_WAIT, |e| secured(e, sa))
            .await;
    let sec = ev
        .iter()
        .rev()
        .find_map(|e| match e {
            Event::Hamterm { id, info } if *id == sa => info.security.clone(),
            _ => None,
        })
        .expect("keine Sicherheitsangaben");
    assert_eq!(sec.peer_call, "OE2XKL");
    assert_eq!(sec.peer_pubkey, hex(&xkl));
    assert_ne!(sec.peer_pubkey, hex(&wao));
}
