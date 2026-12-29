//! Tests des Datei-Kanals mit zwei Engines ohne Netz (`duo`).

use std::path::PathBuf;

use hamterm_ax25::{Control, Frame};

use super::super::duo::{duo, duo_filtered, duo_with, duo_with_versions, text_of, Duo, Side};
use super::super::HState;
use super::{MSG_MODE_NO_COMP, MSG_MODE_ONLY_HAMTERM, MSG_MODE_WAIT, MSG_NOT_IN_MODE, MSG_RX_OFF};
use crate::engine::xfer::MSG_TX_BUSY;
use crate::engine::{
    CommandReply, Event, TransferDirection, TransferInfo, TransferProtocol, TransferState,
    TxCompression, TRANSFER_TIMEOUT_MS,
};
use crate::hmode::filemsg::{FileMsg, StreamInfo};
use crate::hmode::frame::{self, MAX_PAYLOAD};
use crate::transfer::files::{read_meta, write_meta, PartMeta};

const HAMTERM: TransferProtocol = TransferProtocol::Hamterm;

fn transfers(ev: &[Event]) -> Vec<TransferInfo> {
    ev.iter()
        .filter_map(|e| match e {
            Event::Transfer { transfer, .. } => Some(transfer.clone()),
            _ => None,
        })
        .collect()
}

fn states(ev: &[Event], dir: TransferDirection) -> Vec<TransferState> {
    let mut v: Vec<TransferState> = transfers(ev)
        .iter()
        .filter(|t| t.direction == dir)
        .map(|t| t.state)
        .collect();
    v.dedup();
    v
}

fn last(ev: &[Event], dir: TransferDirection) -> TransferInfo {
    transfers(ev)
        .into_iter()
        .rev()
        .find(|t| t.direction == dir)
        .expect("Übertragung gemeldet")
}

fn delivered(ev: &[Event]) -> Vec<u64> {
    ev.iter()
        .filter_map(|e| match e {
            Event::Delivered { send, .. } => Some(*send),
            _ => None,
        })
        .collect()
}

fn active(d: &Duo, side: Side) -> bool {
    let e = match side {
        Side::A => &d.a,
        Side::B => &d.b,
    };
    matches!(e.sessions[&d.sid(side)].hmode, HState::Active(_))
}

/// Testdaten (fest, mit Kennmarken und Zeilenenden darin).
fn data(len: usize) -> Vec<u8> {
    let mut x: u32 = 0x9E37_79B9;
    let mut v: Vec<u8> = (0..len)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 24) as u8
        })
        .collect();
    for at in (0..len.saturating_sub(4)).step_by(997) {
        v[at..at + 4].copy_from_slice(&[0x1A, 0x68, b'\r', b'\n']);
    }
    v
}

fn src(d: &Duo, name: &str, bytes: &[u8]) -> PathBuf {
    let p = d.dir.path().join("src").join(name);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, bytes).unwrap();
    p
}

fn send(d: &mut Duo, side: Side, path: &std::path::Path) -> Result<CommandReply, String> {
    let id = d.sid(side);
    d.eng(side)
        .send_file(id, path, TxCompression::None, HAMTERM)
}

/// Erster Block in einem I-Frame-Info (Beschreibung wie im Monitor).
fn kind_of(info: &[u8]) -> String {
    frame::describe(info).unwrap_or_default()
}

#[tokio::test(start_paused = true)]
async fn file_arrives_with_hash_ok() {
    let mut d = duo();
    d.events(Side::A);
    d.events(Side::B);
    let bytes = data(20 * 1024);
    let p = src(&d, "bericht.bin", &bytes);
    assert_eq!(send(&mut d, Side::A, &p), Ok(CommandReply::None));
    d.run_for(60_000).await;
    let ea = d.events(Side::A);
    let eb = d.events(Side::B);
    let flow = vec![
        TransferState::Waiting,
        TransferState::Running,
        TransferState::Done,
    ];
    assert_eq!(states(&ea, TransferDirection::Tx), flow, "A");
    assert_eq!(states(&eb, TransferDirection::Rx), flow, "B");
    let ta = last(&ea, TransferDirection::Tx);
    assert_eq!(ta.protocol, HAMTERM);
    assert_eq!((ta.size, ta.done), (bytes.len() as u64, bytes.len() as u64));
    let tb = last(&eb, TransferDirection::Rx);
    assert_eq!(tb.protocol, HAMTERM);
    assert_eq!(tb.crc_ok, Some(true), "{tb:?}");
    assert_eq!(tb.name, "bericht.bin");
    let saved = d.dir.path().join("dl-b").join("bericht.bin");
    assert_eq!(tb.path, saved.to_string_lossy());
    assert_eq!(std::fs::read(&saved).unwrap(), bytes);
    // Interne Blöcke melden kein `Delivered`, nichts erscheint als Text.
    assert!(delivered(&ea).is_empty(), "{:?}", delivered(&ea));
    assert_eq!(text_of(&eb), "");
    // Fortschritt höchstens alle 500 ms (Anfang und Ende immer).
    let running = transfers(&eb)
        .iter()
        .filter(|t| t.state == TransferState::Running)
        .count();
    assert!(running >= 2, "Fortschritt gemeldet");
    // Fenster: nie mehr als das Link-Fenster Dateiblöcke unbestätigt.
    assert!(active(&d, Side::A) && active(&d, Side::B));
    let wire: Vec<String> = d
        .iframes_from(Side::A, 0)
        .iter()
        .map(|i| kind_of(i))
        .collect();
    assert!(
        wire.iter().any(|k| k.starts_with("hamterm FILE/0")),
        "Angebot"
    );
    assert!(wire.iter().any(|k| k.starts_with("hamterm FILE/4")), "Ende");
}

#[tokio::test(start_paused = true)]
async fn chat_passes_file_within_window() {
    let mut d = duo();
    let bytes = data(20 * 1024);
    let p = src(&d, "gross.bin", &bytes);
    send(&mut d, Side::A, &p).unwrap();
    d.run_for(1_500).await;
    d.events(Side::A);
    d.events(Side::B);
    let from = d.log.len();
    let Ok(CommandReply::Sent(sid)) = d.a.send_user(d.sa, "Hallo OM\n") else {
        panic!("Chat nicht gesendet");
    };
    d.run_for(60_000).await;
    let sent: Vec<String> = d
        .iframes_from(Side::A, from)
        .iter()
        .map(|i| kind_of(i))
        .collect();
    let chat_at = sent
        .iter()
        .position(|k| k.starts_with("hamterm CHAT"))
        .expect("Chat-Block gesendet");
    let file_before = sent[..chat_at]
        .iter()
        .filter(|k| k.starts_with("hamterm FILE/3"))
        .count();
    // Schnelle Strecke: höchstens Link-Fenster weniger eins vor dem Chat.
    let window = usize::from(hamterm_ax25::LinkParams::default().maxframe) - 1;
    assert!(
        file_before <= window,
        "{file_before} Dateiblöcke vor dem Chat: {:?}",
        &sent[..chat_at]
    );
    assert!(
        sent[chat_at..]
            .iter()
            .any(|k| k.starts_with("hamterm FILE/3")),
        "Datei lief nach dem Chat weiter"
    );
    let eb = d.events(Side::B);
    let chat = eb
        .iter()
        .position(|e| matches!(e, Event::SessionData { text, .. } if text.contains("Hallo OM")))
        .expect("Chat bei B");
    let done = eb
        .iter()
        .position(|e| matches!(e, Event::Transfer { transfer, .. } if transfer.state == TransferState::Done))
        .expect("Datei fertig");
    assert!(chat < done, "Chat vor dem Dateiende");
    assert_eq!(text_of(&eb), "Hallo OM\n");
    // Die Chat-Id wird gemeldet, sonst nichts.
    assert_eq!(delivered(&d.events(Side::A)), vec![sid]);
    assert_eq!(
        std::fs::read(d.dir.path().join("dl-b").join("gross.bin")).unwrap(),
        bytes
    );
}

#[tokio::test(start_paused = true)]
async fn receiver_off_rejects() {
    let mut d = duo_with(|_| {}, |s| s.transfer.autobin_receive = false);
    let p = src(&d, "x.txt", b"hallo");
    send(&mut d, Side::A, &p).unwrap();
    d.run_for(5_000).await;
    let ta = last(&d.events(Side::A), TransferDirection::Tx);
    assert_eq!(ta.state, TransferState::Failed);
    assert_eq!(ta.message.as_deref(), Some(MSG_RX_OFF));
    assert!(!d.dir.path().join("dl-b").join("x.txt").exists());
    // Sendeplatz frei: nächster Versuch geht wieder hinaus.
    assert_eq!(send(&mut d, Side::A, &p), Ok(CommandReply::None));
}

#[tokio::test(start_paused = true)]
async fn reset_during_file_fails_cleanly() {
    let mut d = duo();
    let p = src(&d, "r.bin", &data(20 * 1024));
    send(&mut d, Side::A, &p).unwrap();
    d.run_for(1_500).await;
    d.events(Side::A);
    d.events(Side::B);
    // B baut die Verbindung neu auf (SABM mitten im Datenaustausch).
    let addr = d
        .log
        .iter()
        .rev()
        .find(|(s, _)| *s == Side::B)
        .map(|(_, f)| f.addr.clone())
        .unwrap();
    let sabm = Frame {
        addr,
        control: Control::SABM { p: true },
        pid: None,
        info: Vec::new(),
    };
    d.a.on_frame(super::super::duo::P1, sabm.encode());
    d.run_for(5_000).await;
    let ea = d.events(Side::A);
    let ta = last(&ea, TransferDirection::Tx);
    assert_eq!(ta.state, TransferState::Failed);
    assert_eq!(ta.message.as_deref(), Some("Verbindung neu aufgebaut"));
    assert!(!active(&d, Side::A));
    // B merkt den Neuaufbau ebenfalls (UA mitten im Datenaustausch).
    let mut eb = d.events(Side::B);
    let tb = last(&eb, TransferDirection::Rx);
    assert_eq!(tb.state, TransferState::Failed, "{tb:?}");
    assert_eq!(tb.message.as_deref(), Some("Verbindung neu aufgebaut"));
    assert!(!active(&d, Side::B));
    assert!(
        d.dir.path().join("dl-b").join("r.bin.part").exists(),
        "Teildatei bleibt"
    );
    // Danach Klartext wie ohne Modus; vom Link wiederholte Dateiblöcke
    // erscheinen nicht als Text.
    let from = d.log.len();
    assert!(matches!(
        d.a.send_user(d.sa, "hi\n"),
        Ok(CommandReply::Sent(_))
    ));
    d.run_for(2_000).await;
    assert_eq!(d.iframes_from(Side::A, from), vec![b"hi\r".to_vec()]);
    eb.extend(d.events(Side::B));
    assert_eq!(text_of(&eb), "hi\n");
    // Nach der Nachlauffrist (Standard: T1 3 s × N2 10 + 10 s = 40 s) ohne Filter.
    d.run_for(40_000).await;
    assert!(d.b.sessions[&d.sb].hm_tail.is_none());
    assert!(d.a.sessions[&d.sa].hm_tail.is_none());
}

#[tokio::test(start_paused = true)]
async fn mode_end_fails_both_slots() {
    let mut d = duo();
    // Beide Richtungen gleichzeitig.
    let pa = src(&d, "a.bin", &data(8 * 1024));
    let pb = src(&d, "b.bin", &data(8 * 1024));
    send(&mut d, Side::A, &pa).unwrap();
    send(&mut d, Side::B, &pb).unwrap();
    d.run_for(1_000).await;
    d.events(Side::A);
    d.b.hm_end(d.sb, "Einstellung aus", true);
    d.run_for(1_000).await;
    let ea = d.events(Side::A);
    for dir in [TransferDirection::Tx, TransferDirection::Rx] {
        let t = last(&ea, dir);
        assert_eq!(t.state, TransferState::Failed, "{dir:?}");
        assert_eq!(
            t.message.as_deref(),
            Some("Gegenstelle hat den hamterm-Modus beendet")
        );
    }
    let eb = d.events(Side::B);
    for dir in [TransferDirection::Tx, TransferDirection::Rx] {
        let t = last(&eb, dir);
        assert_eq!(t.state, TransferState::Failed, "{dir:?}");
        assert_eq!(t.message.as_deref(), Some("Einstellung aus"));
    }
    assert!(
        d.dir.path().join("dl-a").join("b.bin.part").exists(),
        "Teildatei bleibt"
    );
    assert!(last(&ea, TransferDirection::Rx).resumable);
    assert!(!active(&d, Side::A) && !active(&d, Side::B));
    assert!(delivered(&ea).is_empty());
}

#[tokio::test(start_paused = true)]
async fn switching_off_sends_bye_and_aborts() {
    let mut d = duo();
    let pa = src(&d, "a.bin", &data(8 * 1024));
    let pb = src(&d, "b.bin", &data(8 * 1024));
    send(&mut d, Side::A, &pa).unwrap();
    send(&mut d, Side::B, &pb).unwrap();
    d.run_for(1_000).await;
    d.events(Side::A);
    d.events(Side::B);
    // Einstellung bei B zur Laufzeit ausgeschaltet.
    d.b.settings.advanced.hamterm_mode = false;
    d.b.hm_mode_switched_off();
    d.pump();
    let eb = d.events(Side::B);
    let ea = d.events(Side::A);
    for dir in [TransferDirection::Tx, TransferDirection::Rx] {
        let t = last(&eb, dir);
        assert_eq!(t.state, TransferState::Aborted, "B {dir:?}");
        assert_eq!(t.message.as_deref(), Some("hamterm-Modus ausgeschaltet"));
        // Gegenstelle bekommt das BYE: Modusende, kein Abbruch durch Nutzer.
        assert_eq!(last(&ea, dir).state, TransferState::Failed, "A {dir:?}");
    }
    // Abgebrochen: Teildatei bei B weg; bei A (gescheitert) bleibt sie.
    assert!(!d.dir.path().join("dl-b").join("a.bin.part").exists());
    assert!(!d.dir.path().join("dl-b").join("a.bin.part.json").exists());
    assert!(d.dir.path().join("dl-a").join("b.bin.part").exists());
    assert!(!active(&d, Side::A) && !active(&d, Side::B));
    assert!(matches!(d.b.sessions[&d.sb].hmode, HState::Off));
    // Danach Klartext in beide Richtungen.
    d.events(Side::A);
    d.events(Side::B);
    d.run_for(45_000).await;
    d.events(Side::A);
    d.events(Side::B);
    let from = d.log.len();
    d.a.send_user(d.sa, "hi\n").unwrap();
    d.b.send_user(d.sb, "yo\n").unwrap();
    d.pump();
    assert_eq!(d.iframes_from(Side::A, from), vec![b"hi\r".to_vec()]);
    assert_eq!(d.iframes_from(Side::B, from), vec![b"yo\r".to_vec()]);
    assert_eq!(text_of(&d.events(Side::B)), "hi\n");
    assert_eq!(text_of(&d.events(Side::A)), "yo\n");
}

#[tokio::test(start_paused = true)]
async fn user_abort_both_sides() {
    let mut d = duo();
    let p = src(&d, "ab.bin", &data(20 * 1024));
    send(&mut d, Side::A, &p).unwrap();
    d.run_for(1_500).await;
    d.events(Side::A);
    d.events(Side::B);
    assert_eq!(d.a.abort_transfer(d.sa), Ok(CommandReply::None));
    let ta = last(&d.events(Side::A), TransferDirection::Tx);
    assert_eq!(ta.state, TransferState::Aborted);
    d.run_for(2_000).await;
    let tb = last(&d.events(Side::B), TransferDirection::Rx);
    assert_eq!(tb.state, TransferState::Aborted);
    assert!(!d.dir.path().join("dl-b").join("ab.bin").exists());
    // Abbruch durch den Sender: Teildatei bleibt zum Fortsetzen.
    assert!(tb.resumable);
    assert!(d.dir.path().join("dl-b").join("ab.bin.part").exists());
    // Nach dem Abbruch keine Datenblöcke mehr (höchstens die schon beim Link).
    let from = d.log.len();
    d.run_for(5_000).await;
    assert!(!d
        .iframes_from(Side::A, from)
        .iter()
        .any(|i| kind_of(i).starts_with("hamterm FILE")));
    assert!(delivered(&d.events(Side::A)).is_empty());
    assert!(active(&d, Side::A) && active(&d, Side::B));
    // Abbruch beim Empfänger: Sender endet ebenfalls.
    send(&mut d, Side::A, &p).unwrap();
    d.run_for(1_500).await;
    d.events(Side::A);
    assert_eq!(d.b.abort_transfer(d.sb), Ok(CommandReply::None));
    d.run_for(2_000).await;
    let ta = last(&d.events(Side::A), TransferDirection::Tx);
    assert_eq!(ta.state, TransferState::Aborted);
    assert_eq!(ta.message.as_deref(), Some("Gegenstelle hat abgebrochen"));
}

#[tokio::test(start_paused = true)]
async fn other_protocols_refused_in_mode() {
    let mut d = duo();
    let p = src(&d, "t.txt", b"Hallo Datei\n");
    for proto in [
        TransferProtocol::AutoBin,
        TransferProtocol::Didadit,
        TransferProtocol::Yapp,
    ] {
        for c in [TxCompression::None, TxCompression::Huffman] {
            assert_eq!(
                d.a.send_file(d.sa, &p, c, proto),
                Err(MSG_MODE_ONLY_HAMTERM.to_string()),
                "{proto:?} {c:?}"
            );
        }
    }
    assert!(!d.a.sessions[&d.sa].comp);
    assert_eq!(
        d.a.send_file(d.sa, &p, TxCompression::Zip, HAMTERM),
        Err(MSG_MODE_NO_COMP.to_string())
    );
    assert_eq!(send(&mut d, Side::A, &p), Ok(CommandReply::None));
    assert_eq!(send(&mut d, Side::A, &p), Err(MSG_TX_BUSY.to_string()));
    // Ohne Modus: hamterm geht nicht.
    let mut d = duo_with(|_| {}, |s| s.advanced.hamterm_mode = false);
    let p = src(&d, "t.txt", b"Hallo Datei\n");
    assert_eq!(send(&mut d, Side::A, &p), Err(MSG_NOT_IN_MODE.to_string()));
}

#[tokio::test(start_paused = true)]
async fn classic_refused_while_offered() {
    // Annahme geht verloren: A bleibt im Zustand Offered.
    let mut d = duo_filtered(
        |_| {},
        |_| {},
        |side, f| !(side == Side::B && f.info.starts_with(b"[hamterm:mode ")),
    );
    assert!(matches!(d.a.sessions[&d.sa].hmode, HState::Offered { .. }));
    let p = src(&d, "t.txt", b"Hallo Datei\n");
    assert_eq!(
        d.a.send_file(d.sa, &p, TxCompression::Huffman, TransferProtocol::AutoBin),
        Err(MSG_MODE_WAIT.to_string())
    );
    assert!(!d.a.sessions[&d.sa].comp, "kein //COMP eingeschaltet");
    assert!(d.a.sessions[&d.sa].xfer.is_none());
}

#[tokio::test(start_paused = true)]
async fn silent_peer_times_out() {
    // Sender: keine Annahme (B verlässt den Modus still).
    let mut d = duo();
    if let Some(s) = d.b.sessions.get_mut(&d.sb) {
        s.hmode = HState::Off;
    }
    let p = src(&d, "t.bin", &data(2_000));
    send(&mut d, Side::A, &p).unwrap();
    d.run_for(TRANSFER_TIMEOUT_MS + 1_000).await;
    let ta = last(&d.events(Side::A), TransferDirection::Tx);
    assert_eq!(ta.state, TransferState::Failed);
    assert!(
        ta.message
            .as_deref()
            .unwrap_or("")
            .contains("Keine Antwort"),
        "{ta:?}"
    );
    // Empfänger: Sender verstummt nach der Annahme.
    let mut d = duo();
    send(&mut d, Side::A, &p).unwrap();
    d.pump();
    if let Some(HState::Active(a)) = d.a.sessions.get_mut(&d.sa).map(|s| &mut s.hmode) {
        a.tx = None;
    }
    d.run_for(TRANSFER_TIMEOUT_MS + 1_000).await;
    let tb = last(&d.events(Side::B), TransferDirection::Rx);
    assert_eq!(tb.state, TransferState::Failed);
    assert!(
        tb.message.as_deref().unwrap_or("").contains("Keine Daten"),
        "{tb:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn disconnect_during_file_stops_sender() {
    let mut d = duo();
    let p = src(&d, "t.bin", &data(20 * 1024));
    send(&mut d, Side::A, &p).unwrap();
    d.run_for(1_500).await;
    d.events(Side::A);
    d.events(Side::B);
    d.a.disconnect(d.sa).unwrap();
    let ta = last(&d.events(Side::A), TransferDirection::Tx);
    assert_eq!(ta.state, TransferState::Failed);
    assert_eq!(ta.message.as_deref(), Some("Verbindung wird getrennt"));
    // Kein Nachschub: das sanfte Trennen ist nach den letzten Bestätigungen durch.
    d.run_for(5_000).await;
    assert_eq!(
        d.a.sessions[&d.sa].link.state(),
        hamterm_ax25::LinkState::Disconnected
    );
    let tb = last(&d.events(Side::B), TransferDirection::Rx);
    assert_eq!(tb.state, TransferState::Failed);
    assert!(tb.resumable);
    assert!(
        d.dir.path().join("dl-b").join("t.bin.part").exists(),
        "Teildatei bleibt"
    );
}

#[tokio::test(start_paused = true)]
async fn offer_fits_small_paclen() {
    let link = hamterm_ax25::LinkParams {
        paclen: 128,
        ..Default::default()
    };
    let mut d = super::super::duo::duo_link(|_| {}, |_| {}, |_, _| true, link);
    assert!(active(&d, Side::A) && active(&d, Side::B));
    // Unter 255 Byte (Grenze für Dateinamen unter Linux), aber weit über
    // dem, was bei Paketlänge 128 ins Angebot passt (128 − 6 − 36 = 86).
    let name = format!("{}.txt", "ä".repeat(100));
    assert!(name.len() > 200 && name.len() <= 255);
    let bytes = data(3_000);
    let p = src(&d, &name, &bytes);
    let from = d.log.len();
    send(&mut d, Side::A, &p).unwrap();
    d.run_for(30_000).await;
    let frames = d.iframes_from(Side::A, from);
    let offer = frames
        .iter()
        .find(|i| kind_of(i).starts_with("hamterm FILE/0"))
        .expect("Angebot in einem Paket");
    assert!(offer.len() <= 128, "{}", offer.len());
    // Der ganze Block steht im Paket (Kennmarke … CRC).
    let pieces = frame::BlockDecoder::new().push(offer, 0);
    assert!(
        matches!(pieces.as_slice(), [frame::Piece::Block(_)]),
        "{pieces:?}"
    );
    assert!(frames.iter().all(|i| i.len() <= 128));
    let tb = last(&d.events(Side::B), TransferDirection::Rx);
    assert_eq!(tb.state, TransferState::Done, "{tb:?}");
    assert_eq!(tb.crc_ok, Some(true));
    assert!(tb.name.ends_with(".txt") && tb.name.len() <= 128 - 6 - 36);
}

/// Grund im REJECT-Block, den B an A sendet.
fn reject_reasons(d: &Duo, from: usize) -> Vec<String> {
    d.iframes_from(Side::B, from)
        .iter()
        .filter_map(|i| match frame::BlockDecoder::new().push(i, 0).first() {
            Some(frame::Piece::Block(b)) if (b.channel, b.kind) == (frame::CH_FILE, 2) => {
                Some(String::from_utf8_lossy(&b.payload).into_owned())
            }
            _ => None,
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn reject_reason_is_generic() {
    // Download-Ordner ist eine Datei: nicht anlegbar.
    let blocker = tempfile::NamedTempFile::new().unwrap();
    let dl = blocker.path().join("unter");
    let dl_s = dl.to_string_lossy().into_owned();
    let mut d = duo_with(|_| {}, move |s| s.transfer.download_dir = dl_s);
    d.events(Side::B);
    let from = d.log.len();
    let p = src(&d, "x.txt", b"hallo");
    send(&mut d, Side::A, &p).unwrap();
    d.run_for(5_000).await;
    assert_eq!(reject_reasons(&d, from), vec!["Empfang nicht möglich"]);
    let tb = last(&d.events(Side::B), TransferDirection::Rx);
    assert_eq!(tb.state, TransferState::Failed);
    assert!(
        tb.message
            .as_deref()
            .unwrap_or("")
            .contains("nicht anlegbar"),
        "Einzelheiten lokal: {tb:?}"
    );
    let ta = last(&d.events(Side::A), TransferDirection::Tx);
    assert_eq!(ta.message.as_deref(), Some("Empfang nicht möglich"));
    // Zu groß angekündigt.
    let mut d = duo();
    d.events(Side::B);
    let from = d.log.len();
    raw_offer(&mut d, u32::MAX, "riesig.bin");
    d.run_for(2_000).await;
    assert_eq!(reject_reasons(&d, from), vec!["Datei zu groß"]);
    let tb = last(&d.events(Side::B), TransferDirection::Rx);
    assert!(
        tb.message.as_deref().unwrap_or("").contains("Grenze"),
        "{tb:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn abort_one_direction_keeps_other() {
    let mut d = duo();
    let ba = data(20 * 1024);
    let pa = src(&d, "hin.bin", &ba);
    let pb = src(&d, "her.bin", &data(20 * 1024));
    send(&mut d, Side::A, &pa).unwrap();
    send(&mut d, Side::B, &pb).unwrap();
    d.run_for(1_500).await;
    d.events(Side::A);
    d.events(Side::B);
    // A bricht nur den Empfang ab.
    assert_eq!(
        d.a.abort_transfer_dir(d.sa, Some(TransferDirection::Rx)),
        Ok(CommandReply::None)
    );
    d.run_for(60_000).await;
    let ea = d.events(Side::A);
    let eb = d.events(Side::B);
    assert_eq!(
        last(&ea, TransferDirection::Rx).state,
        TransferState::Aborted
    );
    assert!(!d.dir.path().join("dl-a").join("her.bin").exists());
    assert!(!d.dir.path().join("dl-a").join("her.bin.part").exists());
    let tb = last(&eb, TransferDirection::Tx);
    assert_eq!(tb.state, TransferState::Aborted);
    assert_eq!(tb.message.as_deref(), Some("Gegenstelle hat abgebrochen"));
    // Die andere Richtung läuft zu Ende.
    assert_eq!(last(&ea, TransferDirection::Tx).state, TransferState::Done);
    let rb = last(&eb, TransferDirection::Rx);
    assert_eq!(rb.state, TransferState::Done);
    assert_eq!(rb.crc_ok, Some(true));
    assert_eq!(
        std::fs::read(d.dir.path().join("dl-b").join("hin.bin")).unwrap(),
        ba
    );
    // Richtung ohne Übertragung: wirkungslos.
    assert_eq!(
        d.a.abort_transfer_dir(d.sa, Some(TransferDirection::Tx)),
        Ok(CommandReply::None)
    );
    assert!(transfers(&d.events(Side::A)).is_empty());
}

#[tokio::test(start_paused = true)]
async fn late_reply_for_aborted_offer_is_not_credited_to_next() {
    let mut d = duo_with(|_| {}, |s| s.transfer.autobin_receive = false);
    let px = src(&d, "x.txt", b"erste Datei");
    let by = data(3_000);
    let py = src(&d, "y.bin", &by);
    // Angebot x, vor jeder Antwort abgebrochen.
    send(&mut d, Side::A, &px).unwrap();
    assert_eq!(d.a.abort_transfer(d.sa), Ok(CommandReply::None));
    // B lehnt x ab; die Ablehnung geht beim ersten Mal verloren und kommt
    // erst mit der Wiederholung (T1), also nach dem Angebot y.
    let mut dropped = false;
    d.pump_with(|side, f| {
        if side == Side::B && !dropped && kind_of(&f.info).starts_with("hamterm FILE/2") {
            dropped = true;
            return false;
        }
        true
    });
    assert!(dropped, "Ablehnung von x gesehen");
    d.b.settings.transfer.autobin_receive = true;
    d.events(Side::A);
    send(&mut d, Side::A, &py).unwrap();
    d.run_for(60_000).await;
    let ea = d.events(Side::A);
    assert_eq!(
        states(&ea, TransferDirection::Tx),
        vec![
            TransferState::Waiting,
            TransferState::Running,
            TransferState::Done
        ]
    );
    let tb = last(&d.events(Side::B), TransferDirection::Rx);
    assert_eq!((tb.state, tb.crc_ok), (TransferState::Done, Some(true)));
    assert_eq!(
        std::fs::read(d.dir.path().join("dl-b").join("y.bin")).unwrap(),
        by
    );
    assert!(super::super::duo::has_debug(&ea, "beendetes Angebot"));
}

/// Angebot von A von Hand (Größe, Name, ungepackt), ohne Datei dahinter.
fn raw_offer(d: &mut Duo, size: u32, name: &str) {
    raw_offer_stream(
        d,
        size,
        name,
        StreamInfo {
            deflate: false,
            size,
            tag: [0; 4],
        },
    );
}

/// Wie `raw_offer`, mit eigenen Strom-Angaben.
fn raw_offer_stream(d: &mut Duo, size: u32, name: &str, si: StreamInfo) {
    let offer = FileMsg::Offer {
        size,
        sha256: [0; 32],
        name: name.into(),
        stream: Some(si),
    };
    d.a.send_raw(d.sa, &frame::encode(&offer.to_block(MAX_PAYLOAD)).unwrap())
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn offer_over_limit_rejected() {
    let mut d = duo();
    d.events(Side::B);
    let from = d.log.len();
    let over = u32::try_from(crate::engine::xfer::MAX_RECEIVE_BYTES + 1).unwrap();
    raw_offer(&mut d, over, "gross.bin");
    d.run_for(2_000).await;
    assert_eq!(reject_reasons(&d, from), vec!["Datei zu groß"]);
    let tb = last(&d.events(Side::B), TransferDirection::Rx);
    assert_eq!(tb.state, TransferState::Failed);
    assert!(!d.dir.path().join("dl-b").join("gross.bin").exists());
    assert!(active(&d, Side::B));
}

#[tokio::test(start_paused = true)]
async fn offer_with_traversal_name_saved_inside_download_dir() {
    let mut d = duo();
    d.events(Side::B);
    raw_offer(&mut d, 3, "../x");
    d.run_for(2_000).await;
    let tb = last(&d.events(Side::B), TransferDirection::Rx);
    assert_eq!(tb.state, TransferState::Waiting, "{tb:?}");
    let dl = d.dir.path().join("dl-b");
    let saved = PathBuf::from(&tb.path);
    assert_eq!(saved.parent(), Some(dl.as_path()), "{saved:?}");
    let mut part = saved.clone().into_os_string();
    part.push(".part");
    assert!(PathBuf::from(part).exists(), "Teildatei im Download-Ordner");
    assert!(!tb.name.contains('/') && !tb.name.contains('\\') && tb.name != "..");
    assert!(!d.dir.path().join("x").exists(), "nichts außerhalb");
}

/// Blöcke des Datei-Kanals, die `side` ab Protokolleintrag `from` sendet.
fn file_blocks(d: &Duo, side: Side, from: usize) -> Vec<frame::Block> {
    let mut dec = frame::BlockDecoder::new();
    d.iframes_from(side, from)
        .iter()
        .flat_map(|i| dec.push(i, 0))
        .filter_map(|p| match p {
            frame::Piece::Block(b) if b.channel == frame::CH_FILE => Some(b),
            _ => None,
        })
        .collect()
}

/// Nachrichten (Version 2) einer Art.
fn msgs(d: &Duo, side: Side, from: usize, kind: u8, version: u8) -> Vec<FileMsg> {
    file_blocks(d, side, from)
        .iter()
        .filter(|b| b.kind == kind)
        .map(|b| FileMsg::from_block(b, version).expect("gültige Nachricht"))
        .collect()
}

fn stream_of(d: &Duo, from: usize) -> StreamInfo {
    match msgs(d, Side::A, from, 0, 2).as_slice() {
        [FileMsg::Offer {
            stream: Some(si), ..
        }] => *si,
        m => panic!("ein Angebot mit Strom erwartet: {m:?}"),
    }
}

fn accept_offsets(d: &Duo, from: usize) -> Vec<u32> {
    msgs(d, Side::B, from, 1, 2)
        .iter()
        .map(|m| match m {
            FileMsg::Accept { offset: Some(o) } => *o,
            m => panic!("{m:?}"),
        })
        .collect()
}

/// Summe der DATA-Nutzdaten von A ab `from`.
fn data_bytes(d: &Duo, from: usize) -> usize {
    file_blocks(d, Side::A, from)
        .iter()
        .filter(|b| b.kind == 3)
        .map(|b| b.payload.len())
        .sum()
}

/// Mäßig packbarer Text (Zufallszahlen in festen Zeilen).
fn mixed(len: usize) -> Vec<u8> {
    let mut v = Vec::new();
    let mut x: u64 = 0x2545_F491_4F6C_DD1D;
    let mut i = 0u32;
    while v.len() < len {
        x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        v.extend_from_slice(format!("{i:05} {x:016x} 73 de OE2WAO\r\n").as_bytes());
        i += 1;
    }
    v.truncate(len);
    v
}

/// Gut packbarer Text.
fn text(len: usize) -> Vec<u8> {
    let mut v = Vec::new();
    let mut i = 0u32;
    while v.len() < len {
        v.extend_from_slice(
            format!(
                "Zeile {i}: 73 de OE2WAO, Packet-Radio über HAMNET, Test {}\r\n",
                i % 7
            )
            .as_bytes(),
        );
        i += 1;
    }
    v.truncate(len);
    v
}

fn dl_b(d: &Duo) -> PathBuf {
    d.dir.path().join("dl-b")
}

fn sha_hex(b: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

#[tokio::test(start_paused = true)]
async fn text_file_is_deflated() {
    let mut d = duo();
    d.events(Side::B);
    let bytes = text(20 * 1024);
    let p = src(&d, "notiz.txt", &bytes);
    let from = d.log.len();
    send(&mut d, Side::A, &p).unwrap();
    d.run_for(60_000).await;
    let si = stream_of(&d, from);
    assert!(si.deflate, "{si:?}");
    let sent = data_bytes(&d, from);
    assert_eq!(sent, si.size as usize);
    assert!(sent * 2 <= bytes.len(), "{sent} von {}", bytes.len());
    assert_eq!(accept_offsets(&d, from), vec![0]);
    let ta = last(&d.events(Side::A), TransferDirection::Tx);
    assert_eq!(
        (ta.state, ta.size, ta.done),
        (TransferState::Done, 20_480, 20_480)
    );
    let tb = last(&d.events(Side::B), TransferDirection::Rx);
    assert_eq!(
        (tb.state, tb.crc_ok),
        (TransferState::Done, Some(true)),
        "{tb:?}"
    );
    assert_eq!(tb.done, bytes.len() as u64);
    assert!(!tb.resumable);
    assert_eq!(std::fs::read(dl_b(&d).join("notiz.txt")).unwrap(), bytes);
    assert!(!dl_b(&d).join("notiz.txt.part").exists());
    assert!(!dl_b(&d).join("notiz.txt.part.json").exists());
}

#[tokio::test(start_paused = true)]
async fn random_file_goes_raw() {
    let mut d = duo();
    let bytes = data(20 * 1024);
    let p = src(&d, "zufall.bin", &bytes);
    let from = d.log.len();
    send(&mut d, Side::A, &p).unwrap();
    d.run_for(60_000).await;
    let si = stream_of(&d, from);
    assert!(!si.deflate);
    assert_eq!(si.size as usize, bytes.len());
    assert_eq!(data_bytes(&d, from), bytes.len());
    let tb = last(&d.events(Side::B), TransferDirection::Rx);
    assert_eq!((tb.state, tb.crc_ok), (TransferState::Done, Some(true)));
    assert_eq!(std::fs::read(dl_b(&d).join("zufall.bin")).unwrap(), bytes);
}

/// Läuft, bis der Empfang bei B etwa die Hälfte hat; liefert die Ereignisse.
async fn run_to_half(d: &mut Duo, total: u64) {
    for _ in 0..400 {
        d.run_for(100).await;
        let eb = d.events(Side::B);
        if transfers(&eb)
            .iter()
            .any(|t| t.direction == TransferDirection::Rx && t.done * 2 >= total)
        {
            return;
        }
    }
    panic!("Hälfte nicht erreicht");
}

/// Teildatei der Datei `name` bei B: (vorhandene Bytes, Begleitdatei da).
fn part_state(d: &Duo, name: &str) -> (u64, bool) {
    let part = dl_b(d).join(format!("{name}.part"));
    let have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    (have, read_meta(&part).is_some())
}

/// Paketlänge und Fenster mitten in der Übertragung ändern: Die Datei kommt
/// trotzdem unversehrt an, der Modus bleibt.
#[tokio::test(start_paused = true)]
async fn link_params_changed_during_file() {
    let mut d = duo();
    let bytes = data(20 * 1024);
    let p = src(&d, "mitten.bin", &bytes);
    send(&mut d, Side::A, &p).unwrap();
    run_to_half(&mut d, bytes.len() as u64).await;
    let from = d.log.len();
    for (paclen, maxframe) in [(60, 1), (200, 7)] {
        let now = d.a.now_ms();
        let s = d.a.sessions.get_mut(&d.sa).unwrap();
        let params = hamterm_ax25::LinkParams {
            paclen,
            maxframe,
            ..s.link.params().clone()
        };
        let out = s.link.set_params(params, now);
        d.a.handle_outputs(d.sa, out);
        d.run_for(1_000).await;
    }
    d.run_for(120_000).await;
    let short = d.iframes_from(Side::A, from);
    assert!(short.iter().any(|i| i.len() == 60), "neue Länge genutzt");
    let tb = last(&d.events(Side::B), TransferDirection::Rx);
    assert_eq!(
        (tb.state, tb.crc_ok),
        (TransferState::Done, Some(true)),
        "{tb:?}"
    );
    assert_eq!(std::fs::read(dl_b(&d).join("mitten.bin")).unwrap(), bytes);
    assert!(active(&d, Side::A) && active(&d, Side::B));
}

#[tokio::test(start_paused = true)]
async fn resume_after_mode_end() {
    let mut d = duo();
    let bytes = data(20 * 1024);
    let p = src(&d, "wieder.bin", &bytes);
    send(&mut d, Side::A, &p).unwrap();
    run_to_half(&mut d, bytes.len() as u64).await;
    d.a.hm_end(d.sa, "Test", true);
    d.run_for(2_000).await;
    let tb = last(&d.events(Side::B), TransferDirection::Rx);
    assert_eq!(tb.state, TransferState::Failed, "{tb:?}");
    assert!(tb.resumable);
    let (have, meta) = part_state(&d, "wieder.bin");
    assert!(meta, "Begleitdatei");
    assert!(have > 0 && have < bytes.len() as u64, "{have}");
    assert!(!active(&d, Side::A) && !active(&d, Side::B));
    // Neuer Modus mit denselben Engines.
    let caps = d.a.sessions[&d.sa].peer_caps.clone();
    d.a.hm_on_sid(d.sa, &caps);
    d.run_for(2_000).await;
    assert!(active(&d, Side::A) && active(&d, Side::B));
    d.events(Side::A);
    d.events(Side::B);
    let from = d.log.len();
    send(&mut d, Side::A, &p).unwrap();
    d.run_for(60_000).await;
    assert_eq!(accept_offsets(&d, from), vec![have as u32]);
    assert_eq!(
        data_bytes(&d, from),
        bytes.len() - have as usize,
        "nur der Rest"
    );
    let eb = d.events(Side::B);
    let first = transfers(&eb)
        .into_iter()
        .find(|t| t.direction == TransferDirection::Rx)
        .unwrap();
    assert_eq!(first.done, have, "Fortschritt beginnt beim Vorhandenen");
    let tb = last(&eb, TransferDirection::Rx);
    assert_eq!(
        (tb.state, tb.crc_ok),
        (TransferState::Done, Some(true)),
        "{tb:?}"
    );
    assert_eq!(tb.name, "wieder.bin");
    assert_eq!(std::fs::read(dl_b(&d).join("wieder.bin")).unwrap(), bytes);
    assert_eq!(part_state(&d, "wieder.bin"), (0, false));
    let ta = last(&d.events(Side::A), TransferDirection::Tx);
    assert_eq!(
        (ta.state, ta.done),
        (TransferState::Done, bytes.len() as u64)
    );
}

#[tokio::test(start_paused = true)]
async fn resume_in_new_connection() {
    let mut d1 = duo();
    let bytes = mixed(30 * 1024);
    let p = src(&d1, "brief.txt", &bytes);
    send(&mut d1, Side::A, &p).unwrap();
    // Gepackter Strom: die Hälfte des Stroms reicht für die halbe Datei.
    run_to_half(&mut d1, bytes.len() as u64).await;
    d1.a.disconnect(d1.sa).unwrap();
    d1.run_for(5_000).await;
    let (have, meta) = part_state(&d1, "brief.txt");
    assert!(meta && have > 0, "{have}");
    // Neue Verbindung, B mit demselben Download-Ordner.
    let dl = dl_b(&d1).to_string_lossy().into_owned();
    let mut d2 = duo_with(|_| {}, move |s| s.transfer.download_dir = dl);
    let p2 = src(&d2, "brief.txt", &bytes);
    let from = d2.log.len();
    send(&mut d2, Side::A, &p2).unwrap();
    d2.run_for(60_000).await;
    let si = stream_of(&d2, from);
    assert!(si.deflate);
    assert_eq!(accept_offsets(&d2, from), vec![have as u32]);
    assert_eq!(data_bytes(&d2, from), si.size as usize - have as usize);
    let tb = last(&d2.events(Side::B), TransferDirection::Rx);
    assert_eq!(
        (tb.state, tb.crc_ok),
        (TransferState::Done, Some(true)),
        "{tb:?}"
    );
    assert_eq!(std::fs::read(dl_b(&d1).join("brief.txt")).unwrap(), bytes);
    assert_eq!(part_state(&d1, "brief.txt"), (0, false));
}

#[tokio::test(start_paused = true)]
async fn tag_mismatch_starts_fresh() {
    let mut d = duo();
    let bytes = data(5_000);
    // Teildatei eines anderen Stroms (z. B. anderer Sender-Version).
    std::fs::create_dir_all(dl_b(&d)).unwrap();
    let old = dl_b(&d).join("t.bin.part");
    std::fs::write(&old, &bytes[..2_000]).unwrap();
    let meta = PartMeta {
        protocol: "hamterm".into(),
        size: 5_000,
        md5: None,
        sha256: Some(sha_hex(&bytes)),
        stream_size: Some(5_000),
        stream_tag: Some("00000000".into()),
        deflate: Some(false),
    };
    write_meta(&old, &meta).unwrap();
    let p = src(&d, "t.bin", &bytes);
    let from = d.log.len();
    send(&mut d, Side::A, &p).unwrap();
    d.run_for(60_000).await;
    assert_ne!(stream_of(&d, from).tag, [0; 4]);
    assert_eq!(accept_offsets(&d, from), vec![0]);
    assert_eq!(data_bytes(&d, from), bytes.len());
    let tb = last(&d.events(Side::B), TransferDirection::Rx);
    assert_eq!(
        (tb.state, tb.crc_ok),
        (TransferState::Done, Some(true)),
        "{tb:?}"
    );
    assert_eq!(tb.name, "t (2).bin");
    assert_eq!(std::fs::read(dl_b(&d).join("t (2).bin")).unwrap(), bytes);
    // Die fremde Teildatei bleibt unberührt.
    assert_eq!(std::fs::read(&old).unwrap(), &bytes[..2_000]);
    assert_eq!(read_meta(&old), Some(meta));
}

#[tokio::test(start_paused = true)]
async fn aborted_jpeg_saved_as_incomplete() {
    let mut d = duo();
    // Zufall mit JPEG-Kopf: geht ungepackt.
    let mut bytes = data(20 * 1024);
    bytes[..2].copy_from_slice(&[0xFF, 0xD8]);
    let p = src(&d, "foto.jpg", &bytes);
    send(&mut d, Side::A, &p).unwrap();
    run_to_half(&mut d, bytes.len() as u64).await;
    d.events(Side::B);
    assert_eq!(d.a.abort_transfer(d.sa), Ok(CommandReply::None));
    d.run_for(2_000).await;
    let tb = last(&d.events(Side::B), TransferDirection::Rx);
    assert_eq!(tb.state, TransferState::Aborted);
    let bild = dl_b(&d).join("foto (unvollständig).jpg");
    assert_eq!(tb.incomplete.as_deref(), Some(&*bild.to_string_lossy()));
    // Teildatei bleibt zum Fortsetzen; das Bild ist ihr Inhalt plus `FF D9`.
    let part = std::fs::read(dl_b(&d).join("foto.jpg.part")).unwrap();
    assert!(!part.is_empty() && part.len() < bytes.len());
    let mut want = part.clone();
    want.extend_from_slice(&[0xFF, 0xD9]);
    assert_eq!(std::fs::read(&bild).unwrap(), want);
    assert!(tb.resumable);
    // Zweiter Abbruch derselben Datei: freier Name, nichts überschrieben.
    send(&mut d, Side::A, &p).unwrap();
    d.run_for(300).await;
    d.events(Side::B);
    d.a.hm_end(d.sa, "Test", true);
    d.run_for(2_000).await;
    let tb = last(&d.events(Side::B), TransferDirection::Rx);
    assert_eq!(tb.state, TransferState::Failed, "{tb:?}");
    let zweit = dl_b(&d).join("foto (unvollständig) (2).jpg");
    assert_eq!(tb.incomplete.as_deref(), Some(&*zweit.to_string_lossy()));
    assert!(zweit.exists());
    assert_eq!(std::fs::read(&bild).unwrap(), want);
}

#[tokio::test(start_paused = true)]
async fn no_incomplete_image_for_other_files() {
    let mut d = duo();
    // Gepackter Strom (Text unter JPEG-Namen) und Nicht-Bild: kein Bild.
    for name in ["notiz.jpg", "zufall.bin"] {
        let bytes = if name.ends_with(".jpg") {
            mixed(60 * 1024)
        } else {
            data(20 * 1024)
        };
        let p = src(&d, name, &bytes);
        send(&mut d, Side::A, &p).unwrap();
        run_to_half(&mut d, bytes.len() as u64).await;
        d.events(Side::B);
        assert_eq!(d.a.abort_transfer(d.sa), Ok(CommandReply::None));
        d.run_for(2_000).await;
        let tb = last(&d.events(Side::B), TransferDirection::Rx);
        assert_eq!(tb.state, TransferState::Aborted, "{name}");
        assert_eq!(tb.incomplete, None, "{name}");
    }
    let namen: Vec<String> = std::fs::read_dir(dl_b(&d))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        !namen.iter().any(|n| n.contains("unvollständig")),
        "{namen:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn receiver_abort_deletes_part() {
    let mut d = duo();
    let p = src(&d, "weg.bin", &data(20 * 1024));
    send(&mut d, Side::A, &p).unwrap();
    d.run_for(1_500).await;
    assert!(part_state(&d, "weg.bin").1);
    d.events(Side::B);
    assert_eq!(d.b.abort_transfer(d.sb), Ok(CommandReply::None));
    let tb = last(&d.events(Side::B), TransferDirection::Rx);
    assert_eq!(tb.state, TransferState::Aborted);
    assert!(!tb.resumable);
    assert_eq!(part_state(&d, "weg.bin"), (0, false));
    assert!(!dl_b(&d).join("weg.bin.part").exists());
    d.run_for(2_000).await;
    let ta = last(&d.events(Side::A), TransferDirection::Tx);
    assert_eq!(ta.state, TransferState::Aborted);
}

/// Setzt die Änderungszeit von `path` um `days` Tage zurück.
fn age(path: &std::path::Path, days: u64) {
    let f = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    let t = std::time::SystemTime::now() - std::time::Duration::from_secs(days * 86_400);
    f.set_modified(t).unwrap();
}

#[tokio::test(start_paused = true)]
async fn sweep_removes_old_hamterm_parts() {
    let mut d = duo();
    let dl = dl_b(&d);
    std::fs::create_dir_all(&dl).unwrap();
    let mk = |name: &str, protocol: &str, days: u64| {
        let part = dl.join(name);
        std::fs::write(&part, b"123").unwrap();
        let m = PartMeta {
            protocol: protocol.into(),
            size: 10,
            ..PartMeta::default()
        };
        write_meta(&part, &m).unwrap();
        let mut json = part.clone().into_os_string();
        json.push(".json");
        age(std::path::Path::new(&json), days);
        part
    };
    let old = mk("alt.bin.part", "hamterm", 8);
    let young = mk("jung.bin.part", "hamterm", 6);
    let dida = mk("d.bin.part", "didadit", 8);
    let p = src(&d, "neu.txt", b"hallo");
    send(&mut d, Side::A, &p).unwrap();
    d.run_for(10_000).await;
    assert!(
        !old.exists() && read_meta(&old).is_none(),
        "alte hamterm-Teildatei weg"
    );
    assert!(young.exists() && read_meta(&young).is_some());
    assert!(
        dida.exists() && read_meta(&dida).is_some(),
        "DIDADIT bleibt"
    );
    assert_eq!(std::fs::read(dl.join("neu.txt")).unwrap(), b"hallo");
}

#[tokio::test(start_paused = true)]
async fn v1_peer_file_like_5a() {
    let mut d = duo_with_versions(2, 1);
    assert!(active(&d, Side::A) && active(&d, Side::B));
    let bytes = text(20 * 1024);
    let p = src(&d, "alt.txt", &bytes);
    let from = d.log.len();
    send(&mut d, Side::A, &p).unwrap();
    d.run_for(1_500).await;
    // Wie 5a: Datei direkt unter ihrem Namen, keine Teildatei.
    assert!(dl_b(&d).join("alt.txt").exists());
    assert!(!dl_b(&d).join("alt.txt.part").exists());
    d.run_for(60_000).await;
    let offers = file_blocks(&d, Side::A, from);
    let offer = offers.iter().find(|b| b.kind == 0).expect("Angebot");
    assert_eq!(offer.payload.len(), 36 + "alt.txt".len(), "Format 1");
    assert_eq!(&offer.payload[36..], b"alt.txt");
    let accepts: Vec<_> = file_blocks(&d, Side::B, from)
        .into_iter()
        .filter(|b| b.kind == 1)
        .collect();
    assert_eq!(accepts.len(), 1);
    assert!(accepts[0].payload.is_empty(), "Annahme ohne Offset");
    assert_eq!(data_bytes(&d, from), bytes.len(), "ungepackt");
    let tb = last(&d.events(Side::B), TransferDirection::Rx);
    assert_eq!((tb.state, tb.crc_ok), (TransferState::Done, Some(true)));
    assert!(!tb.resumable);
    assert_eq!(std::fs::read(dl_b(&d).join("alt.txt")).unwrap(), bytes);
    assert!(!dl_b(&d).join("alt.txt.part.json").exists());
}

#[tokio::test(start_paused = true)]
async fn untrusted_stream_values_rejected() {
    let mut d = duo();
    d.events(Side::B);
    let from = d.log.len();
    // Strom über 11 MB.
    raw_offer_stream(
        &mut d,
        1_000,
        "a.bin",
        StreamInfo {
            deflate: true,
            size: 11 * 1024 * 1024 + 1,
            tag: [0; 4],
        },
    );
    d.run_for(2_000).await;
    // Ungepackt, aber Stromgröße ≠ Dateigröße.
    raw_offer_stream(
        &mut d,
        1_000,
        "b.bin",
        StreamInfo {
            deflate: false,
            size: 999,
            tag: [0; 4],
        },
    );
    d.run_for(2_000).await;
    assert_eq!(
        reject_reasons(&d, from),
        vec!["Datei zu groß", "Empfang nicht möglich"]
    );
    assert!(std::fs::read_dir(dl_b(&d)).map_or(true, |mut r| r.next().is_none()));
    assert!(active(&d, Side::B));
}

#[tokio::test(start_paused = true)]
async fn accept_offset_past_end_aborts() {
    let mut d = duo();
    let p = src(&d, "k.bin", &data(3_000));
    send(&mut d, Side::A, &p).unwrap();
    // Annahme von B unterwegs gegen eine mit zu großem Offset tauschen.
    let fake = FileMsg::Accept {
        offset: Some(3_001),
    };
    let wire = frame::encode(&fake.to_block(MAX_PAYLOAD)).unwrap();
    let from = d.log.len();
    d.pump_with(|side, f| {
        if side == Side::B && kind_of(&f.info).starts_with("hamterm FILE/1") {
            f.info = wire.clone();
        }
        true
    });
    d.run_for(2_000).await;
    let ta = last(&d.events(Side::A), TransferDirection::Tx);
    assert_eq!(ta.state, TransferState::Failed);
    assert_eq!(ta.message.as_deref(), Some("Fortsetzen nicht möglich"));
    let sent = file_blocks(&d, Side::A, from);
    assert!(sent.iter().any(|b| b.kind == 5), "ABORT_TX");
    assert!(!sent.iter().any(|b| b.kind == 3), "keine Daten");
}

/// Nachricht von A von Hand auf den Datei-Kanal.
fn raw_msg(d: &mut Duo, m: &FileMsg) {
    d.a.send_raw(d.sa, &frame::encode(&m.to_block(MAX_PAYLOAD)).unwrap())
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn deflate_bomb_fails_without_file() {
    let mut d = duo();
    d.events(Side::B);
    // 100 KB Nullen gepackt, angekündigt als Datei mit 1000 Byte.
    let z = super::deflate(&vec![0u8; 100 * 1024]).unwrap();
    assert!(z.len() < MAX_PAYLOAD, "{}", z.len());
    raw_offer_stream(
        &mut d,
        1_000,
        "bombe.bin",
        StreamInfo {
            deflate: true,
            size: u32::try_from(z.len()).unwrap(),
            tag: [0; 4],
        },
    );
    d.run_for(2_000).await;
    raw_msg(&mut d, &FileMsg::Data(z));
    raw_msg(&mut d, &FileMsg::End);
    d.run_for(2_000).await;
    let tb = last(&d.events(Side::B), TransferDirection::Rx);
    assert_eq!(tb.state, TransferState::Failed, "{tb:?}");
    assert_eq!(tb.message.as_deref(), Some("Mehr Daten als angekündigt"));
    assert!(!dl_b(&d).join("bombe.bin").exists());
    assert!(!dl_b(&d).join("bombe.bin.part").exists());
    assert!(!dl_b(&d).join("bombe.bin.part.json").exists());
    assert!(active(&d, Side::B));
}

#[tokio::test(start_paused = true)]
async fn data_over_stream_size_aborts_rx() {
    let mut d = duo();
    d.events(Side::B);
    raw_offer(&mut d, 10, "lang.bin");
    d.run_for(2_000).await;
    assert!(
        dl_b(&d).join("lang.bin.part").exists(),
        "Teildatei angelegt"
    );
    let from = d.log.len();
    raw_msg(&mut d, &FileMsg::Data(vec![7; 11]));
    d.run_for(2_000).await;
    let tb = last(&d.events(Side::B), TransferDirection::Rx);
    assert_eq!(tb.state, TransferState::Failed, "{tb:?}");
    assert_eq!(tb.message.as_deref(), Some("Mehr Daten als angekündigt"));
    assert!(
        file_blocks(&d, Side::B, from).iter().any(|b| b.kind == 6),
        "ABORT_RX"
    );
    assert!(!dl_b(&d).join("lang.bin.part").exists());
    assert!(!dl_b(&d).join("lang.bin.part.json").exists());
    assert!(!dl_b(&d).join("lang.bin").exists());
}

/// Auf einer schnellen Strecke (Test-Duo ohne Laufzeit) nutzt die Datei das
/// Link-Fenster bis auf einen Platz: Je Umlauf (T2 = 200 ms) gehen
/// `maxframe − 1` Blöcke, nicht nur `FILE_WINDOW_BLOCKS` (vorher 8,2 s).
#[tokio::test(start_paused = true)]
async fn fast_link_uses_whole_window() {
    let mut d = duo();
    d.events(Side::A);
    d.events(Side::B);
    let bytes = data(20 * 1024);
    let p = src(&d, "schnell.bin", &bytes);
    send(&mut d, Side::A, &p).unwrap();
    let start = d.a.now_ms();
    let mut ms = None;
    for _ in 0..600 {
        d.run_for(100).await;
        if d
            .events(Side::B)
            .iter()
            .any(|e| matches!(e, Event::Transfer { transfer, .. } if transfer.state == TransferState::Done))
        {
            ms = Some(d.a.now_ms() - start);
            break;
        }
    }
    let ms = ms.expect("Datei fertig");
    eprintln!("20 KB in {ms} ms");
    assert!(ms <= 6_000, "20 KB brauchten {ms} ms");
}
