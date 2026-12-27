//! AutoBIN zwischen zwei Engines über AXUDP auf 127.0.0.1 (Ports
//! 27800–27899). Download-Ordner je Test im Temp-Ordner.

mod common;

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{pair, payload, Pair};
use hamterm_app::{
    Command, CommandReply, Event, SessionId, TransferDirection, TransferInfo, TransferProtocol,
    TransferState, TxCompression,
};

fn transfers(ev: &[Event], sid: SessionId) -> Vec<TransferInfo> {
    ev.iter()
        .filter_map(|e| match e {
            Event::Transfer { id, transfer } if *id == sid => Some(transfer.clone()),
            _ => None,
        })
        .collect()
}

/// Zustandsfolge ohne wiederholte Fortschrittsmeldungen.
fn states(ev: &[Event], sid: SessionId) -> Vec<TransferState> {
    let mut v: Vec<TransferState> = transfers(ev, sid).iter().map(|t| t.state).collect();
    v.dedup();
    v
}

fn text(ev: &[Event], sid: SessionId) -> String {
    ev.iter()
        .filter_map(|e| match e {
            Event::SessionData { id, text, .. } if *id == sid => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn comp_events(ev: &[Event], sid: SessionId) -> Vec<(bool, bool)> {
    ev.iter()
        .filter_map(|e| match e {
            Event::Compression { id, on, by_peer } if *id == sid => Some((*on, *by_peer)),
            _ => None,
        })
        .collect()
}

fn send_file(p: &Pair, path: &Path, c: TxCompression) -> Result<CommandReply, String> {
    p.a.cmd(Command::SendFile {
        session: p.sa,
        path: path.to_path_buf(),
        compression: c,
        protocol: TransferProtocol::AutoBin,
    })
}

const FLOW: [TransferState; 3] = [
    TransferState::Waiting,
    TransferState::Running,
    TransferState::Done,
];

/// A sendet `data` als `name` mit Kompression `c`; prüft Ereignisse und
/// liefert (Ereignisse A, Ereignisse B, gespeicherter Pfad bei B).
async fn transfer_ok(
    p: &mut Pair,
    name: &str,
    data: &[u8],
    c: TxCompression,
) -> (Vec<Event>, Vec<Event>, PathBuf) {
    let src = p.src(name, data);
    assert_eq!(send_file(p, &src, c), Ok(CommandReply::None));
    let (sa, sb) = (p.sa, p.sb);
    let ev_b = p.b.until_end("Ende B", sb).await;
    let ev_a = p.a.until_end("Ende A", sa).await;
    assert_eq!(states(&ev_a, sa), FLOW, "A");
    assert_eq!(states(&ev_b, sb), FLOW, "B");
    let ta = transfers(&ev_a, sa).pop().unwrap();
    assert_eq!(ta.direction, TransferDirection::Tx);
    assert_eq!(ta.done, ta.size);
    assert_eq!(ta.path, src.to_string_lossy());
    let tb = transfers(&ev_b, sb).pop().unwrap();
    assert_eq!(tb.direction, TransferDirection::Rx);
    assert_eq!(tb.crc_ok, Some(true));
    assert_eq!(tb.size, ta.size);
    assert_eq!(tb.done, tb.size);
    let path = PathBuf::from(&tb.path);
    assert_eq!(path.parent(), Some(p.dl_b().as_path()));
    assert!(!p.dl_b().join(format!("{}.part", tb.name)).exists());
    // B-Terminal: Kopfzeile ja, Binärdaten nein.
    let tb_text = text(&ev_b, sb);
    assert!(tb_text.contains("#BIN#"), "{tb_text:?}");
    assert!(!tb_text.contains("#BIN#9"), "{tb_text:?}");
    assert!(!tb_text.contains("//COMP 0"), "{tb_text:?}");
    (ev_a, ev_b, path)
}

#[tokio::test]
async fn send_plain_file_arrives_unchanged() {
    let mut p = pair(27800, true, None).await;
    let data = payload(5000);
    let (ev_a, ev_b, path) = transfer_ok(&mut p, "daten.bin", &data, TxCompression::None).await;
    assert_eq!(path.file_name().unwrap(), "daten.bin");
    assert_eq!(std::fs::read(&path).unwrap(), data);
    assert!(comp_events(&ev_a, p.sa).is_empty());
    assert!(comp_events(&ev_b, p.sb).is_empty());
    // Danach ist die Sitzung wieder Text; gleicher Name → `(2)`.
    let (sa, sb) = (p.sa, p.sb);
    p.a.cmd(Command::Send {
        session: sa,
        text: "nachher\n".into(),
    })
    .unwrap();
    let ev = p
        .b
        .until("Text", |e| {
            matches!(e, Event::SessionData { id, text, .. } if *id == sb && text.contains("nachher"))
        })
        .await;
    assert!(text(&ev, sb).contains("nachher\n"));
    let (_, _, path2) = transfer_ok(&mut p, "daten.bin", &data, TxCompression::None).await;
    assert_eq!(path2.file_name().unwrap(), "daten (2).bin");
    assert_eq!(std::fs::read(&path2).unwrap(), data);
}

#[tokio::test]
async fn send_with_huffman_switches_comp_on_and_off() {
    let mut p = pair(27810, true, None).await;
    let data = payload(5000);
    let (mut ev_a, mut ev_b, path) =
        transfer_ok(&mut p, "comp.bin", &data, TxCompression::Huffman).await;
    assert_eq!(std::fs::read(&path).unwrap(), data);
    let (sa, sb) = (p.sa, p.sb);
    // Nach dem Ende schaltet A aus, B folgt.
    if comp_events(&ev_a, sa).len() < 2 {
        ev_a.extend(
            p.a.until(
                "A aus",
                |e| matches!(e, Event::Compression { id, on: false, .. } if *id == sa),
            )
            .await,
        );
    }
    if comp_events(&ev_b, sb).len() < 2 {
        ev_b.extend(
            p.b.until(
                "B aus",
                |e| matches!(e, Event::Compression { id, on: false, .. } if *id == sb),
            )
            .await,
        );
    }
    assert_eq!(comp_events(&ev_a, sa), vec![(true, false), (false, false)]);
    assert_eq!(comp_events(&ev_b, sb), vec![(true, true), (false, true)]);
}

#[tokio::test]
async fn send_with_zip_delivers_zip() {
    let mut p = pair(27820, true, None).await;
    let data = b"73 de OE2WAO, ein Text zum Packen.\r\n".repeat(150);
    let (_, _, path) = transfer_ok(&mut p, "notiz.txt", &data, TxCompression::Zip).await;
    assert_eq!(path.file_name().unwrap(), "notiz.txt.zip");
    let mut ar = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
    let mut e = ar.by_index(0).unwrap();
    assert_eq!(e.name(), "notiz.txt");
    let mut back = Vec::new();
    e.read_to_end(&mut back).unwrap();
    assert_eq!(back, data);
    assert!(std::fs::metadata(&path).unwrap().len() < data.len() as u64);
}

#[tokio::test]
async fn receiver_off_sender_times_out() {
    let mut p = pair(27830, false, Some(1500)).await;
    let src = p.src("x.bin", &payload(500));
    send_file(&p, &src, TxCompression::None).unwrap();
    let (sa, sb) = (p.sa, p.sb);
    let ev = p.a.until_end("Ende A", sa).await;
    let t = transfers(&ev, sa).pop().unwrap();
    assert_eq!(t.state, TransferState::Failed);
    assert!(t.message.unwrap().contains("#OK#"));
    let ev_b = p.b.collect_for(Duration::from_millis(300)).await;
    assert!(transfers(&ev_b, sb).is_empty());
    assert!(
        text(&ev_b, sb).contains("#BIN#500#"),
        "Kopfzeile bleibt Text"
    );
    assert!(!p.dl_b().exists() || std::fs::read_dir(p.dl_b()).unwrap().count() == 0);
}

/// Größere Datei, damit die Übertragung eine Weile läuft (über AXUDP auf
/// 127.0.0.1 etwa 6 KB/s wegen der Bestätigungsverzögerung).
const BIG: usize = 40_000;

#[tokio::test]
async fn abort_on_receiver_drops_part_and_swallows_rest() {
    let mut p = pair(27840, true, None).await;
    let data = payload(BIG);
    let src = p.src("gross.bin", &data);
    send_file(&p, &src, TxCompression::None).unwrap();
    let (sa, sb) = (p.sa, p.sb);
    let mut ev_b = p
        .b
        .until("B läuft", |e| {
            matches!(e, Event::Transfer { id, transfer } if *id == sb && transfer.state == TransferState::Running)
        })
        .await;
    p.b.cmd(Command::AbortTransfer {
        session: sb,
        direction: None,
    })
    .unwrap();
    ev_b.extend(p.b.until_end("B abgebrochen", sb).await);
    assert_eq!(
        transfers(&ev_b, sb).pop().unwrap().state,
        TransferState::Aborted
    );
    assert!(!p.dl_b().join("gross.bin.part").exists());
    assert!(!p.dl_b().join("gross.bin").exists());
    // A hört auf; B zeigt von den Blöcken unterwegs nichts, Text danach schon.
    let ev_a = p.a.until_end("Ende A", sa).await;
    let t = transfers(&ev_a, sa).pop().unwrap();
    assert_eq!(t.state, TransferState::Failed);
    assert!(t.message.unwrap().contains("#ABORT#"));
    assert!(t.done < BIG as u64);
    p.a.cmd(Command::Send {
        session: sa,
        text: "wieder Text\n".into(),
    })
    .unwrap();
    ev_b.extend(
        p.b.until("Text", |e| {
            matches!(e, Event::SessionData { id, text, .. } if *id == sb && text.contains("wieder Text"))
        })
        .await,
    );
    let t = text(&ev_b, sb);
    let after = &t[t.find("#BIN#").unwrap()..];
    let after = &after[after.find('\n').unwrap() + 1..];
    assert_eq!(after, "wieder Text\n", "keine Binärdaten im Terminal");
}

#[tokio::test]
async fn abort_on_sender_ends_receive() {
    let mut p = pair(27890, true, None).await;
    let src = p.src("gross.bin", &payload(BIG));
    send_file(&p, &src, TxCompression::None).unwrap();
    let (sa, sb) = (p.sa, p.sb);
    let mut ev_b = p
        .b
        .until("B läuft", |e| {
            matches!(e, Event::Transfer { id, transfer } if *id == sb && transfer.state == TransferState::Running)
        })
        .await;
    p.a.cmd(Command::AbortTransfer {
        session: sa,
        direction: None,
    })
    .unwrap();
    // B wartet nicht auf die Frist, sondern endet mit dem Abbruch.
    ev_b.extend(p.b.until_end("Ende B", sb).await);
    let t = transfers(&ev_b, sb).pop().unwrap();
    assert_eq!(t.state, TransferState::Failed);
    assert!(t.message.unwrap().contains("#ABORT#"));
    assert_eq!(std::fs::read_dir(p.dl_b()).unwrap().count(), 0);
    p.a.cmd(Command::Send {
        session: sa,
        text: "wieder Text\n".into(),
    })
    .unwrap();
    ev_b.extend(
        p.b.until("Text", |e| {
            matches!(e, Event::SessionData { id, text, .. } if *id == sb && text.contains("wieder Text"))
        })
        .await,
    );
    let t = text(&ev_b, sb);
    let after = &t[t.find("#BIN#").unwrap()..];
    let after = &after[after.find('\n').unwrap() + 1..];
    assert_eq!(after, "wieder Text\n", "keine Binärdaten im Terminal");
}

#[tokio::test]
async fn disconnect_during_send_fails_both() {
    let mut p = pair(27850, true, None).await;
    let data = payload(BIG);
    let src = p.src("weg.bin", &data);
    send_file(&p, &src, TxCompression::None).unwrap();
    let (sa, sb) = (p.sa, p.sb);
    p.b.until("B läuft", |e| {
        matches!(e, Event::Transfer { id, transfer } if *id == sb && transfer.state == TransferState::Running)
    })
    .await;
    // Text während des Sendens ist gesperrt.
    assert_eq!(
        p.a.cmd(Command::Send {
            session: sa,
            text: "x\n".into(),
        }),
        Err("Dateiübertragung läuft".to_string())
    );
    p.b.cmd(Command::Disconnect { session: sb }).unwrap();
    let ev_b = p.b.until_end("Ende B", sb).await;
    assert_eq!(
        transfers(&ev_b, sb).pop().unwrap().state,
        TransferState::Failed
    );
    let ev_a = p.a.until_end("Ende A", sa).await;
    assert_eq!(
        transfers(&ev_a, sa).pop().unwrap().state,
        TransferState::Failed
    );
    assert!(!p.dl_b().join("weg.bin.part").exists());
    assert!(!p.dl_b().join("weg.bin").exists());
}

#[tokio::test]
async fn send_file_errors() {
    let p = pair(27860, true, None).await;
    let leer = p.src("leer.bin", b"");
    assert!(send_file(&p, &leer, TxCompression::None).is_err());
    assert!(send_file(&p, &p.tmp.path().join("fehlt"), TxCompression::None).is_err());
    let ok = p.src("ok.bin", b"x");
    assert_eq!(
        send_file(&p, &ok, TxCompression::None),
        Ok(CommandReply::None)
    );
    let e = send_file(&p, &ok, TxCompression::None).unwrap_err();
    assert!(e.contains("Dateiübertragung"), "{e}");
}

/// Mail-Automatik (RawTap): AutoBIN nur, wenn Binärempfang ausdrücklich
/// erlaubt ist – wie DIDADIT, auch bei ausgeschaltetem Dateiempfang in den
/// Optionen. So holt der Mail-Abruf eine Binärmail eines Box-Kontos mit
/// `ALTER BINMODE` AutoBIN.
#[tokio::test]
async fn automation_receives_autobin_only_when_allowed() {
    let mut p = pair(27870, false, None).await;
    let (sa, sb) = (p.sa, p.sb);
    p.b.cmd(Command::RawTap {
        session: sb,
        on: true,
    })
    .unwrap();
    // Gesperrt: die Kopfzeile bleibt Text, keine Übertragung, kein `#OK#`.
    p.a.cmd(Command::SendRaw {
        session: sa,
        data: b"#BIN#5#|1#zu.txt\rGESPERRT\r".to_vec(),
    })
    .unwrap();
    let ev =
        p.b.until("Text bei B", |e| {
            matches!(e, Event::SessionData { id, text, .. } if *id == sb && text.contains("GESPERRT"))
        })
        .await;
    assert!(transfers(&ev, sb).is_empty());
    assert!(text(&ev, sb).contains("#BIN#5"));
    // Erlaubt: AutoBIN von A kommt im Download-Ordner von B an.
    p.b.cmd(Command::AutomationDidadit {
        session: sb,
        on: true,
    })
    .unwrap();
    // Kopfzeile mitten im Mailtext (Text folgt im selben Frame): bleibt
    // Text, auch wenn Binärempfang erlaubt ist.
    p.a.cmd(Command::SendRaw {
        session: sa,
        data: b"#BIN#5#|1#falle.txt\rIM TEXT\r".to_vec(),
    })
    .unwrap();
    let ev =
        p.b.until("Text bei B", |e| {
            matches!(e, Event::SessionData { id, text, .. } if *id == sb && text.contains("IM TEXT"))
        })
        .await;
    assert!(transfers(&ev, sb).is_empty());
    let data = payload(5000);
    let src = p.src("bild.png", &data);
    assert_eq!(
        send_file(&p, &src, TxCompression::None),
        Ok(CommandReply::None)
    );
    let ev = p.b.until_end("Ende B", sb).await;
    assert_eq!(states(&ev, sb), FLOW);
    let tb = transfers(&ev, sb).pop().unwrap();
    assert_eq!(tb.protocol, TransferProtocol::AutoBin);
    assert_eq!(tb.crc_ok, Some(true));
    assert_eq!(std::fs::read(&tb.path).unwrap(), data);
    // Kopfzeile als Text (wie im Terminal), die Daten nicht.
    let t = text(&ev, sb);
    assert!(t.contains("#BIN#5000"), "{t}");
    assert!(
        t.len() < 200,
        "keine Binärdaten als Text: {} Zeichen",
        t.len()
    );
    p.a.until_end("Ende A", sa).await;
    // Danach wieder Text (z. B. der Prompt der Box).
    p.a.cmd(Command::SendRaw {
        session: sa,
        data: b"1(OE2WAO)-->".to_vec(),
    })
    .unwrap();
    p.b.until("Prompt bei B", |e| {
        matches!(e, Event::SessionData { id, text, .. } if *id == sb && text.contains("(OE2WAO)-->"))
    })
    .await;
}
