//! DIDADIT zwischen zwei Engines über AXUDP auf 127.0.0.1 (Ports
//! 27900–27929). Empfang: A spricht DIDADIT von Hand (`Command::SendRaw`);
//! Senden: A per `SendFile`. B empfängt. Download-Ordner je Test im
//! Temp-Ordner.

mod common;

use std::io::Read;
use std::path::Path;
use std::time::Duration;

use common::{pair, payload, Pair};
use hamterm_app::transfer::didadit::{
    data_payload, encode_block, md5_bytes, md5_hex, BlockType, Info,
};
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

const MARKER: &[u8] = b"\n#DIDADIT#\n";

/// INFO-Block für `name` mit `data`.
fn info(name: &str, data: &[u8]) -> Vec<u8> {
    let i = Info {
        filename: name.into(),
        path: String::new(),
        size: data.len() as u64,
        md5: md5_hex(data),
        time: 1_000_000_000,
        blocksize: 4096,
    };
    encode_block(BlockType::Info, None, &i.to_data())
}

/// DATA-Blöcke zu 2048 Bytes ab `from`.
fn data_blocks(data: &[u8], from: usize) -> Vec<u8> {
    let md5 = md5_bytes(data);
    let mut out = Vec::new();
    for (i, c) in data[from..].chunks(2048).enumerate() {
        let off = (from + i * 2048) as u32;
        out.extend(encode_block(
            BlockType::Data,
            Some(&md5),
            &data_payload(off, c),
        ));
    }
    out
}

fn fin(data: &[u8]) -> Vec<u8> {
    encode_block(BlockType::Fin, Some(&md5_bytes(data)), &[])
}

/// Ganze Sendung: Zeile, INFO, DATA, FIN.
fn wire(name: &str, data: &[u8]) -> Vec<u8> {
    let mut w = MARKER.to_vec();
    w.extend(info(name, data));
    w.extend(data_blocks(data, 0));
    w.extend(fin(data));
    w
}

/// Sendet `bytes` von A aus, je Stück zwischen den Schnittstellen `cuts`
/// ein eigener `SendRaw` (also eigene Frames).
fn send_split(p: &Pair, bytes: &[u8], cuts: &[usize]) {
    let mut at = 0;
    for &c in cuts.iter().chain(std::iter::once(&bytes.len())) {
        if c > at {
            p.a.cmd(Command::SendRaw {
                session: p.sa,
                data: bytes[at..c].to_vec(),
            })
            .unwrap();
            at = c;
        }
    }
}

const FLOW: [TransferState; 3] = [
    TransferState::Waiting,
    TransferState::Running,
    TransferState::Done,
];

/// Sendet `data` als `name` in der Aufteilung `cuts` und prüft B.
async fn receive_ok(p: &mut Pair, name: &str, data: &[u8], cuts: &[usize]) {
    let w = wire(name, data);
    send_split(p, &w, cuts);
    let sb = p.sb;
    let ev = p.b.until_end("Ende B", sb).await;
    assert_eq!(states(&ev, sb), FLOW);
    let t = transfers(&ev, sb).pop().unwrap();
    assert_eq!(t.protocol, TransferProtocol::Didadit);
    assert_eq!(t.crc_ok, Some(true));
    assert!(!t.resumable);
    assert_eq!((t.size, t.done), (data.len() as u64, data.len() as u64));
    assert_eq!(std::fs::read(p.dl_b().join(name)).unwrap(), data);
    assert!(!p.dl_b().join(format!("{name}.part")).exists());
    assert!(!p.dl_b().join(format!("{name}.part.json")).exists());
    // B-Terminal: genau die Zeile, keine Binärdaten. Das LF vor der Zeile
    // fällt nur weg, wenn A's Kennzeile (endet mit CR) vorher ankam – ein
    // Wettlauf mit dem Verbindungsaufbau, daher führende Leerzeilen egal.
    assert_eq!(text(&ev, sb).trim_start_matches('\n'), "#DIDADIT#\n");
    // A bekommt `#OK#` (Text) vor dem START-Block.
    let sa = p.sa;
    let ev_a =
        p.a.until(
            "#OK# bei A",
            |e| matches!(e, Event::SessionData { id, text, .. } if *id == sa && text.contains("#OK#")),
        )
        .await;
    assert!(text(&ev_a, sa).contains("#OK#"));
}

#[tokio::test]
async fn receive_all_in_one_frame() {
    let mut p = pair(27900, true, None).await;
    let w = wire("hello.txt", b"hello");
    assert!(w.len() <= 256, "passt in einen Frame: {}", w.len());
    receive_ok(&mut p, "hello.txt", b"hello", &[]).await;
}

#[tokio::test]
async fn receive_block_by_block() {
    let mut p = pair(27905, true, None).await;
    let data = payload(5000);
    let w = wire("daten.bin", &data);
    let info_end = MARKER.len() + info("daten.bin", &data).len();
    let data_end = w.len() - fin(&data).len();
    receive_ok(
        &mut p,
        "daten.bin",
        &data,
        &[MARKER.len(), info_end, data_end],
    )
    .await;
}

#[tokio::test]
async fn receive_with_odd_cuts() {
    let mut p = pair(27910, true, None).await;
    // A beantwortet die Kennzeile von B mit der eigenen. Erst wenn sie durch
    // ist senden, sonst gerät sie zwischen zwei Stücke der ersten Zeile.
    let sb = p.sb;
    p.b.until(
        "Kennzeile bei B",
        |e| matches!(e, Event::PeerDetected { id, .. } if *id == sb),
    )
    .await;
    let data = payload(3000);
    let w = wire("krumm.bin", &data);
    // Schnitte mitten in Zeile und Blöcken.
    let cuts: Vec<usize> = (5..w.len()).step_by(97).collect();
    receive_ok(&mut p, "krumm.bin", &data, &cuts).await;
}

#[tokio::test]
async fn receive_off_keeps_everything_text() {
    let mut p = pair(27915, false, None).await;
    let w = wire("hello.txt", b"hello");
    send_split(&p, &w, &[]);
    let (sa, sb) = (p.sa, p.sb);
    let ev_b =
        p.b.until("Text bei B", |e| {
            matches!(e, Event::SessionData { id, text, .. } if *id == sb && text.contains("VERSION"))
        })
        .await;
    assert!(transfers(&ev_b, sb).is_empty());
    let tb = text(&ev_b, sb);
    assert!(tb.contains("#DIDADIT#") && tb.contains("FILENAME=hello.txt"));
    let ev_a = p.a.collect_for(Duration::from_millis(500)).await;
    assert!(!text(&ev_a, sa).contains("#OK#"), "keine Antwort");
    assert!(!p.dl_b().exists() || std::fs::read_dir(p.dl_b()).unwrap().count() == 0);
}

#[tokio::test]
async fn send_blocked_and_disconnect_keeps_part() {
    let mut p = pair(27920, true, None).await;
    let data = payload(5000);
    let md5 = md5_bytes(&data);
    let mut w = MARKER.to_vec();
    w.extend(info("teil.bin", &data));
    w.extend(encode_block(
        BlockType::Data,
        Some(&md5),
        &data_payload(0, &data[..2048]),
    ));
    send_split(&p, &w, &[]);
    let (sa, sb) = (p.sa, p.sb);
    p.b.until("B läuft", |e| {
        matches!(e, Event::Transfer { id, transfer } if *id == sb && transfer.state == TransferState::Running)
    })
    .await;
    // Text-Senden auf B während des Empfangs ist gesperrt.
    assert_eq!(
        p.b.cmd(Command::Send {
            session: sb,
            text: "x\n".into(),
        }),
        Err("Dateiübertragung läuft".to_string())
    );
    p.a.cmd(Command::Disconnect { session: sa }).unwrap();
    let ev = p.b.until_end("Ende B", sb).await;
    let t = transfers(&ev, sb).pop().unwrap();
    assert_eq!(t.state, TransferState::Failed);
    assert!(t.resumable);
    let part = p.dl_b().join("teil.bin.part");
    assert_eq!(std::fs::read(&part).unwrap(), &data[..2048]);
    assert!(p.dl_b().join("teil.bin.part.json").exists());
    assert!(!p.dl_b().join("teil.bin").exists());
}

// --- Senden (A per `SendFile` mit DIDADIT) ---

fn send_didadit(p: &Pair, path: &Path, c: TxCompression) -> Result<CommandReply, String> {
    p.a.cmd(Command::SendFile {
        session: p.sa,
        path: path.to_path_buf(),
        compression: c,
        protocol: TransferProtocol::Didadit,
    })
}

/// Zufallsdaten mit `#BIN#`-Zeile, `#DIDADIT#`-Zeile und C0/DB-Bytes.
fn tricky(len: usize) -> Vec<u8> {
    let mut d = payload(len);
    let line = b"\r#DIDADIT#\r";
    d[2000..2000 + line.len()].copy_from_slice(line);
    d[2500..2504].copy_from_slice(&[0xC0, 0xDB, 0xDC, 0xDD]);
    d
}

/// Größere Datei, damit die Übertragung eine Weile läuft.
const BIG: usize = 40_000;

async fn until_running(p: &mut Pair, min_done: u64) -> Vec<Event> {
    let sb = p.sb;
    p.b.until("B läuft", |e| {
        matches!(e, Event::Transfer { id, transfer } if *id == sb
            && transfer.state == TransferState::Running && transfer.done >= min_done)
    })
    .await
}

#[tokio::test]
async fn send_engine_to_engine() {
    let mut p = pair(27902, true, None).await;
    let data = tricky(5000);
    let src = p.src("daten.bin", &data);
    assert_eq!(
        send_didadit(&p, &src, TxCompression::None),
        Ok(CommandReply::None)
    );
    let (sa, sb) = (p.sa, p.sb);
    let ev_b = p.b.until_end("Ende B", sb).await;
    let ev_a = p.a.until_end("Ende A", sa).await;
    assert_eq!(states(&ev_a, sa), FLOW, "A");
    assert_eq!(states(&ev_b, sb), FLOW, "B");
    let ta = transfers(&ev_a, sa).pop().unwrap();
    assert_eq!(ta.protocol, TransferProtocol::Didadit);
    assert_eq!(ta.direction, TransferDirection::Tx);
    assert_eq!((ta.size, ta.done), (5000, 5000));
    assert_eq!(ta.path, src.to_string_lossy());
    let tb = transfers(&ev_b, sb).pop().unwrap();
    assert_eq!(tb.protocol, TransferProtocol::Didadit);
    assert_eq!(tb.crc_ok, Some(true));
    assert_eq!(std::fs::read(p.dl_b().join("daten.bin")).unwrap(), data);
    assert!(!p.dl_b().join("daten.bin.part").exists());
    // Terminals: nur die Protokollzeilen, keine Binärdaten.
    assert_eq!(text(&ev_b, sb), "#DIDADIT#\n");
    assert_eq!(text(&ev_a, sa), "#OK#\n");
    // Danach wieder Text.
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
    assert_eq!(text(&ev, sb), "nachher\n");
}

#[tokio::test]
async fn send_resumes_after_receiver_abort() {
    let mut p = pair(27907, true, None).await;
    let data = tricky(BIG);
    let src = p.src("gross.bin", &data);
    send_didadit(&p, &src, TxCompression::None).unwrap();
    let (sa, sb) = (p.sa, p.sb);
    let mut ev_b = until_running(&mut p, 2048).await;
    p.b.cmd(Command::AbortTransfer {
        session: sb,
        direction: None,
    })
    .unwrap();
    ev_b.extend(p.b.until_end("B abgebrochen", sb).await);
    let tb = transfers(&ev_b, sb).pop().unwrap();
    assert_eq!(tb.state, TransferState::Aborted);
    assert!(tb.resumable);
    let part = p.dl_b().join("gross.bin.part");
    let have = std::fs::metadata(&part).unwrap().len();
    assert!(have >= 2048 && have < BIG as u64, "{have}");
    let ev_a = p.a.until_end("A Ende", sa).await;
    assert_eq!(
        transfers(&ev_a, sa).pop().unwrap().state,
        TransferState::Failed
    );
    // B schluckt nachlaufende Blöcke, bis 6 s Ruhe ist (ein Frame von A
    // danach verlängert einmal): erst warten, bis auf der Verbindung nichts
    // mehr läuft (keine Statistik-Meldung).
    loop {
        let ev = p.b.collect_for(Duration::from_millis(1000)).await;
        if !ev
            .iter()
            .any(|e| matches!(e, Event::SessionStats { id, .. } if *id == sb))
        {
            break;
        }
    }
    tokio::time::sleep(Duration::from_millis(11_600)).await;
    send_didadit(&p, &src, TxCompression::None).unwrap();
    ev_b.extend(p.b.until_end("Ende B", sb).await);
    let ev_a = p.a.until_end("Ende A", sa).await;
    let ta = transfers(&ev_a, sa);
    let first_run = ta
        .iter()
        .find(|t| t.state == TransferState::Running)
        .unwrap();
    assert!(first_run.done > 0, "fortgesetzt ab {}", first_run.done);
    assert_eq!(first_run.done, have);
    assert_eq!(ta.last().unwrap().state, TransferState::Done);
    let tb = transfers(&ev_b, sb).pop().unwrap();
    assert_eq!(tb.state, TransferState::Done);
    assert_eq!(tb.crc_ok, Some(true));
    assert_eq!(tb.name, "gross.bin");
    assert_eq!(std::fs::read(p.dl_b().join("gross.bin")).unwrap(), data);
    assert!(!part.exists());
    // Terminal von B: keine Binärdaten aus beiden Durchgängen.
    assert_eq!(text(&ev_b, sb), "#DIDADIT#\n#DIDADIT#\n");
}

#[tokio::test]
async fn send_zip() {
    let mut p = pair(27912, true, None).await;
    let data = b"73 de OE2WAO, ein Text zum Packen.\r\n".repeat(150);
    let src = p.src("notiz.txt", &data);
    send_didadit(&p, &src, TxCompression::Zip).unwrap();
    let (sa, sb) = (p.sa, p.sb);
    let ev_b = p.b.until_end("Ende B", sb).await;
    let ev_a = p.a.until_end("Ende A", sa).await;
    assert_eq!(states(&ev_a, sa), FLOW);
    let ta = transfers(&ev_a, sa).pop().unwrap();
    assert_eq!(ta.name, "notiz.txt.zip");
    let tb = transfers(&ev_b, sb).pop().unwrap();
    assert_eq!(tb.crc_ok, Some(true));
    let path = p.dl_b().join("notiz.txt.zip");
    let mut ar = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
    let mut e = ar.by_index(0).unwrap();
    assert_eq!(e.name(), "notiz.txt");
    let mut back = Vec::new();
    e.read_to_end(&mut back).unwrap();
    assert_eq!(back, data);
}

#[tokio::test]
async fn wrong_md5_in_info_is_reported() {
    let mut p = pair(27917, true, None).await;
    let data = payload(3000);
    let i = Info {
        filename: "falsch.bin".into(),
        path: String::new(),
        size: data.len() as u64,
        md5: "0123456789abcdef0123456789abcdef".into(),
        time: 1_000_000_000,
        blocksize: 4096,
    };
    let mut w = MARKER.to_vec();
    w.extend(encode_block(BlockType::Info, None, &i.to_data()));
    w.extend(data_blocks(&data, 0));
    w.extend(fin(&data));
    send_split(&p, &w, &[]);
    let sb = p.sb;
    let ev = p.b.until_end("Ende B", sb).await;
    let t = transfers(&ev, sb).pop().unwrap();
    assert_eq!(t.state, TransferState::Done);
    assert_eq!(t.crc_ok, Some(false));
    assert!(t.message.unwrap().contains("MD5"));
    assert_eq!(std::fs::read(p.dl_b().join("falsch.bin")).unwrap(), data);
}

#[tokio::test]
async fn disconnect_while_sending_keeps_part() {
    let mut p = pair(27922, true, None).await;
    let data = tricky(BIG);
    let src = p.src("weg.bin", &data);
    send_didadit(&p, &src, TxCompression::None).unwrap();
    let (sa, sb) = (p.sa, p.sb);
    until_running(&mut p, 1).await;
    assert_eq!(
        p.a.cmd(Command::Send {
            session: sa,
            text: "x\n".into(),
        }),
        Err("Dateiübertragung läuft".to_string())
    );
    p.a.cmd(Command::Disconnect { session: sa }).unwrap();
    let ev_a = p.a.until_end("Ende A", sa).await;
    assert_eq!(
        transfers(&ev_a, sa).pop().unwrap().state,
        TransferState::Failed
    );
    let ev_b = p.b.until_end("Ende B", sb).await;
    let tb = transfers(&ev_b, sb).pop().unwrap();
    assert_eq!(tb.state, TransferState::Failed);
    assert!(tb.resumable);
    let part = p.dl_b().join("weg.bin.part");
    let have = std::fs::read(&part).unwrap();
    assert!(!have.is_empty() && have.len() < BIG);
    assert_eq!(have, &data[..have.len()]);
    assert!(p.dl_b().join("weg.bin.part.json").exists());
    assert!(!p.dl_b().join("weg.bin").exists());
}

#[tokio::test]
async fn abort_on_sender_ends_receiver() {
    let mut p = pair(27924, true, None).await;
    let data = tricky(BIG);
    let src = p.src("stop.bin", &data);
    send_didadit(&p, &src, TxCompression::None).unwrap();
    let (sa, sb) = (p.sa, p.sb);
    let mut ev_b = until_running(&mut p, 1).await;
    p.a.cmd(Command::AbortTransfer {
        session: sa,
        direction: None,
    })
    .unwrap();
    let ev_a = p.a.until_end("Ende A", sa).await;
    assert_eq!(
        transfers(&ev_a, sa).pop().unwrap().state,
        TransferState::Aborted
    );
    ev_b.extend(p.b.until_end("Ende B", sb).await);
    let tb = transfers(&ev_b, sb).pop().unwrap();
    assert!(
        matches!(tb.state, TransferState::Failed | TransferState::Aborted),
        "{tb:?}"
    );
    assert!(tb.resumable);
    // Danach Text von A: im Terminal von B nur Zeile und Text.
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
    assert_eq!(text(&ev_b, sb), "#DIDADIT#\nwieder Text\n");
}

#[tokio::test]
async fn send_times_out_without_ok() {
    let mut p = pair(27926, false, Some(1500)).await;
    let src = p.src("x.bin", &payload(500));
    send_didadit(&p, &src, TxCompression::None).unwrap();
    let (sa, sb) = (p.sa, p.sb);
    let ev = p.a.until_end("Ende A", sa).await;
    let t = transfers(&ev, sa).pop().unwrap();
    assert_eq!(t.state, TransferState::Failed);
    assert!(t.message.unwrap().contains("#OK#"));
    let ev_b = p.b.collect_for(Duration::from_millis(300)).await;
    assert!(transfers(&ev_b, sb).is_empty());
    assert!(text(&ev_b, sb).contains("#DIDADIT#"));
    // Danach darf A wieder Text senden.
    assert!(p
        .a
        .cmd(Command::Send {
            session: sa,
            text: "x\n".into(),
        })
        .is_ok());
}

/// Mail-Automatik (RawTap): DIDADIT nur, wenn ausdrücklich erlaubt – dann
/// auch bei ausgeschaltetem Dateiempfang in den Optionen.
#[tokio::test]
async fn automation_receives_didadit_only_when_allowed() {
    let mut p = pair(27970, false, None).await;
    let sb = p.sb;
    p.b.cmd(Command::RawTap {
        session: sb,
        on: true,
    })
    .unwrap();
    // Gesperrt: alles bleibt Text, keine Übertragung.
    send_split(&p, &wire("zu.txt", b"zu"), &[]);
    let ev =
        p.b.until("Text bei B", |e| {
            matches!(e, Event::SessionData { id, text, .. } if *id == sb && text.contains("VERSION"))
        })
        .await;
    assert!(transfers(&ev, sb).is_empty());
    // Erlaubt: Empfang in den Download-Ordner, Verlauf als Transfer.
    p.b.cmd(Command::AutomationDidadit {
        session: sb,
        on: true,
    })
    .unwrap();
    let data = payload(5000);
    let mut w = b"Kopf der Mail\nStarte DIDADIT-Download\n".to_vec();
    w.extend(wire("bild.png", &data));
    send_split(&p, &w, &[20, 60]);
    let ev = p.b.until_end("Ende B", sb).await;
    assert_eq!(states(&ev, sb), FLOW);
    assert_eq!(std::fs::read(p.dl_b().join("bild.png")).unwrap(), data);
    let t = text(&ev, sb);
    assert!(t.contains("Starte DIDADIT-Download"), "{t}");
    assert!(!t.contains("bild.png"), "keine Blöcke als Text: {t}");
    // Danach wieder Text (z. B. der Prompt der Box).
    p.a.cmd(Command::SendRaw {
        session: p.sa,
        data: b"1(OE2WAO)-->".to_vec(),
    })
    .unwrap();
    p.b.until("Prompt bei B", |e| {
        matches!(e, Event::SessionData { id, text, .. } if *id == sb && text.contains("(OE2WAO)-->"))
    })
    .await;
}

/// Mail-Automatik (RawTap) sendet eine Binärmail: `SendFile` mit DIDADIT
/// läuft wie im Terminal; danach kommt der Text der Gegenstelle (Prompt
/// der Box) wieder als Rohdaten an.
#[tokio::test]
async fn automation_sends_didadit() {
    let mut p = pair(27974, true, None).await;
    let sa = p.sa;
    p.a.cmd(Command::RawTap {
        session: sa,
        on: true,
    })
    .unwrap();
    let data = tricky(5000);
    let src = p.src("bild.jpg", &data);
    assert_eq!(
        send_didadit(&p, &src, TxCompression::None),
        Ok(CommandReply::None)
    );
    let sb = p.sb;
    let ev_b = p.b.until_end("Ende B", sb).await;
    let ev_a = p.a.until_end("Ende A", sa).await;
    assert_eq!(states(&ev_a, sa), FLOW, "A");
    assert_eq!(states(&ev_b, sb), FLOW, "B");
    assert_eq!(std::fs::read(p.dl_b().join("bild.jpg")).unwrap(), data);
    p.b.cmd(Command::Send {
        session: sb,
        text: "3 Zeilen gespeichert.\n1(OE2WAO)-->".into(),
    })
    .unwrap();
    p.a.until("Prompt bei A", |e| {
        matches!(e, Event::SessionRaw { id, data } if *id == sa
            && String::from_utf8_lossy(data).contains("(OE2WAO)-->"))
    })
    .await;
}
