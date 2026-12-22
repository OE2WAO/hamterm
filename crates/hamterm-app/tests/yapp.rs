//! YAPP zwischen zwei Engines über AXUDP auf 127.0.0.1 (Ports
//! 27930–27959). Empfang: A spielt den YAPP-Sender von Hand
//! (`Command::SendRaw`, jedes Paket ein eigener Frame); Senden: A per
//! `SendFile`. B empfängt. Download-Ordner je Test im Temp-Ordner.

mod common;

use std::io::Read;
use std::path::Path;
use std::time::Duration;

use common::{pair, payload, Pair};
use hamterm_app::monitor::Dir;
use hamterm_app::transfer::huffman;
use hamterm_app::transfer::yapp::{build_dt, build_hd, EF, ET, SI};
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

/// So erscheinen YAPP-Steuerbytes im Terminal (Steuerzeichenbilder).
fn pic(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&b| match b {
            0..=0x1F => char::from_u32(0x2400 + u32::from(b)).unwrap(),
            _ => b as char,
        })
        .collect()
}

/// Jedes Stück ein eigener `SendRaw` (eigene Frames).
fn send(p: &Pair, parts: &[Vec<u8>]) {
    for d in parts {
        p.a.cmd(Command::SendRaw {
            session: p.sa,
            data: d.clone(),
        })
        .unwrap();
    }
}

/// DT-Blöcke zu 250 Bytes ab `from` (mit Prüfsumme bei `chk`).
fn blocks(data: &[u8], from: usize, chk: bool) -> Vec<Vec<u8>> {
    data[from..].chunks(250).map(|c| build_dt(c, chk)).collect()
}

/// Ganze Sendung als YAPP-C (Header mit Datum): SI, HD, DT …, EF, ET.
fn yappc_wire(name: &str, data: &[u8]) -> Vec<Vec<u8>> {
    let mut v = vec![
        SI.to_vec(),
        build_hd(name, data.len() as u64, Some(0x5A6E_645C)),
    ];
    v.extend(blocks(data, 0, true));
    v.push(EF.to_vec());
    v.push(ET.to_vec());
    v
}

/// Wartet, bis A die Bytes `want` (als Terminaltext) von B bekommen hat.
async fn a_sees(p: &mut Pair, want: &[u8]) -> String {
    let sa = p.sa;
    let mut seen = String::new();
    let want = pic(want);
    let ev =
        p.a.until("Antwort bei A", |e| {
            if let Event::SessionData { id, text, .. } = e {
                if *id == sa {
                    seen.push_str(text);
                }
            }
            seen.contains(&want)
        })
        .await;
    text(&ev, sa)
}

const FLOW: [TransferState; 3] = [
    TransferState::Waiting,
    TransferState::Running,
    TransferState::Done,
];

#[tokio::test]
async fn si_exactly_starts_receive() {
    let mut p = pair(27930, true, None).await;
    let data = payload(3000);
    send(&p, &yappc_wire("daten.bin", &data));
    let sb = p.sb;
    let ev = p.b.until_end("Ende B", sb).await;
    assert_eq!(states(&ev, sb), FLOW);
    let t = transfers(&ev, sb).pop().unwrap();
    assert_eq!(t.protocol, TransferProtocol::Yapp);
    let json = serde_json::to_string(&t).unwrap();
    assert!(json.contains(r#""protocol":"yapp""#), "{json}");
    assert_eq!(t.crc_ok, Some(true));
    assert!(!t.resumable);
    assert_eq!((t.size, t.done), (3000, 3000));
    assert_eq!(std::fs::read(p.dl_b().join("daten.bin")).unwrap(), data);
    assert!(!p.dl_b().join("daten.bin.part").exists());
    assert!(!p.dl_b().join("daten.bin.part.json").exists());
    // A bekommt RR, RT, AF, AT (in dieser Reihenfolge).
    let ta = a_sees(&mut p, &[6, 1, 6, 6, 6, 3, 6, 4]).await;
    assert_eq!(ta, pic(&[6, 1, 6, 6, 6, 3, 6, 4]));
}

#[tokio::test]
async fn si_inside_text_frame_does_not_start() {
    let mut p = pair(27933, true, None).await;
    send(&p, &[b"hallo\r\x05\x01".to_vec(), b"\r".to_vec()]);
    let (sa, sb) = (p.sa, p.sb);
    let ev = p.b.collect_for(Duration::from_millis(800)).await;
    assert_eq!(text(&ev, sb), format!("hallo\n{}\n", pic(&SI)));
    assert!(transfers(&ev, sb).is_empty());
    let ev_a = p.a.collect_for(Duration::from_millis(300)).await;
    assert_eq!(text(&ev_a, sa), "", "keine Antwort");
}

#[tokio::test]
async fn si_with_autobin_receive_off_is_text() {
    let mut p = pair(27936, false, None).await;
    send(&p, &[SI.to_vec(), b"\rEnde\r".to_vec()]);
    let (sa, sb) = (p.sa, p.sb);
    let ev =
        p.b.until(
            "Text bei B",
            |e| matches!(e, Event::SessionData { id, text, .. } if *id == sb && text.contains("Ende")),
        )
        .await;
    assert_eq!(text(&ev, sb), format!("{}\nEnde\n", pic(&SI)));
    assert!(transfers(&ev, sb).is_empty());
    let ev_a = p.a.collect_for(Duration::from_millis(500)).await;
    assert_eq!(text(&ev_a, sa), "", "keine Antwort");
}

#[tokio::test]
async fn data_never_in_terminal() {
    let mut p = pair(27939, true, None).await;
    // Daten mit Steuerzeilen und YAPP-Steuerbytes, Plain-YAPP (ohne Datum).
    let mut data = payload(4000);
    data[500..504].copy_from_slice(&[5, 1, 6, 5]);
    let mut wire = vec![SI.to_vec(), build_hd("roh.bin", 4000, None)];
    wire.extend(blocks(&data, 0, false));
    wire.push(EF.to_vec());
    wire.push(ET.to_vec());
    wire.push(b"nachher\r".to_vec());
    send(&p, &wire);
    let sb = p.sb;
    let mut ev = p.b.until_end("Ende B", sb).await;
    ev.extend(
        p.b.until("Text", |e| {
            matches!(e, Event::SessionData { id, text, .. } if *id == sb && text.contains("nachher"))
        })
        .await,
    );
    assert_eq!(transfers(&ev, sb).pop().unwrap().state, TransferState::Done);
    assert_eq!(std::fs::read(p.dl_b().join("roh.bin")).unwrap(), data);
    assert_eq!(text(&ev, sb), "nachher\n");
    // A: Plain-YAPP wird mit RF beantwortet.
    a_sees(&mut p, &[6, 1, 6, 2, 6, 3, 6, 4]).await;
}

/// SI, Header (mit Datum) und die ersten `n` Blöcke von `data`.
fn start_only(name: &str, data: &[u8], n: usize) -> Vec<Vec<u8>> {
    let mut v = vec![
        SI.to_vec(),
        build_hd(name, data.len() as u64, Some(0x5A6E_645C)),
    ];
    v.extend(blocks(data, 0, true).into_iter().take(n));
    v
}

async fn until_running(p: &mut Pair) -> Vec<Event> {
    let sb = p.sb;
    p.b.until("B läuft", |e| {
        matches!(e, Event::Transfer { id, transfer } if *id == sb
            && transfer.state == TransferState::Running)
    })
    .await
}

/// Wartet, bis die Teildatei `len` Bytes hat.
async fn part_reaches(p: &Pair, name: &str, len: u64) {
    let part = p.dl_b().join(format!("{name}.part"));
    for _ in 0..200 {
        if std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0) == len {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("Teildatei erreicht {len} Bytes nicht");
}

#[tokio::test]
async fn text_send_blocked_during_receive() {
    let mut p = pair(27942, true, None).await;
    let data = payload(3000);
    send(&p, &start_only("sperre.bin", &data, 2));
    let sb = p.sb;
    until_running(&mut p).await;
    assert_eq!(
        p.b.cmd(Command::Send {
            session: sb,
            text: "x\n".into(),
        }),
        Err("Dateiübertragung läuft".to_string())
    );
}

#[tokio::test]
async fn disconnect_keeps_part_resumable() {
    let mut p = pair(27945, true, None).await;
    let data = payload(3000);
    send(&p, &start_only("teil.bin", &data, 2));
    let (sa, sb) = (p.sa, p.sb);
    until_running(&mut p).await;
    part_reaches(&p, "teil.bin", 500).await;
    p.a.cmd(Command::Disconnect { session: sa }).unwrap();
    let ev = p.b.until_end("Ende B", sb).await;
    let t = transfers(&ev, sb).pop().unwrap();
    assert_eq!(t.state, TransferState::Failed);
    assert!(t.resumable);
    let part = p.dl_b().join("teil.bin.part");
    assert_eq!(std::fs::read(&part).unwrap(), &data[..500]);
    assert!(p.dl_b().join("teil.bin.part.json").exists());
    assert!(!p.dl_b().join("teil.bin").exists());
}

#[tokio::test]
async fn resume_after_receiver_abort() {
    let mut p = pair(27948, true, None).await;
    let data = payload(3000);
    send(&p, &start_only("weiter.bin", &data, 3));
    let sb = p.sb;
    let mut ev_b = until_running(&mut p).await;
    part_reaches(&p, "weiter.bin", 750).await;
    p.b.cmd(Command::AbortTransfer {
        session: sb,
        direction: None,
    })
    .unwrap();
    ev_b.extend(p.b.until_end("B abgebrochen", sb).await);
    let tb = transfers(&ev_b, sb).pop().unwrap();
    assert_eq!(tb.state, TransferState::Aborted);
    assert!(tb.resumable);
    // A bekommt CN "Aborted by user".
    let mut cn = vec![0x18, 15];
    cn.extend_from_slice(b"Aborted by user");
    a_sees(&mut p, &cn).await;
    // B schluckt 5 s lang nachlaufende Daten; danach wieder Text.
    tokio::time::sleep(Duration::from_millis(5600)).await;
    // Zweiter Versuch: B antwortet RE mit 750 Bytes (YAPP-C).
    send(
        &p,
        &[
            SI.to_vec(),
            build_hd("weiter.bin", data.len() as u64, Some(0x5A6E_645C)),
        ],
    );
    a_sees(&mut p, &[0x15, 0x08, b'R', 0, b'7', b'5', b'0', 0, b'C', 0]).await;
    let mut rest = blocks(&data, 750, true);
    rest.push(EF.to_vec());
    rest.push(ET.to_vec());
    send(&p, &rest);
    ev_b.extend(p.b.until_end("Ende B", sb).await);
    let runs: Vec<TransferInfo> = transfers(&ev_b, sb);
    let second_wait = runs
        .iter()
        .rev()
        .find(|t| t.state == TransferState::Waiting)
        .unwrap();
    assert_eq!(second_wait.done, 750, "fortgesetzt ab 750");
    let tb = runs.last().unwrap();
    assert_eq!(tb.state, TransferState::Done);
    assert_eq!(tb.crc_ok, Some(true));
    assert_eq!(tb.name, "weiter.bin");
    assert_eq!(std::fs::read(p.dl_b().join("weiter.bin")).unwrap(), data);
    assert!(!p.dl_b().join("weiter.bin.part").exists());
    assert!(!p.dl_b().join("weiter.bin.part.json").exists());
    // Terminal von B: keine Binärdaten aus beiden Durchgängen.
    assert_eq!(text(&ev_b, sb), "");
}

// --- Senden (A per `SendFile` mit YAPP) ---

fn send_yapp(p: &Pair, path: &Path, c: TxCompression) -> Result<CommandReply, String> {
    p.a.cmd(Command::SendFile {
        session: p.sa,
        path: path.to_path_buf(),
        compression: c,
        protocol: TransferProtocol::Yapp,
    })
}

/// Zufallsdaten mit SI (`05 01`), CN-Byte (`18`) und CA (`06 05`).
fn tricky(len: usize) -> Vec<u8> {
    let mut d = payload(len);
    d[700..706].copy_from_slice(&[0x05, 0x01, 0x18, 0x06, 0x05, 0x15]);
    d[2000..2002].copy_from_slice(&[0x05, 0x01]);
    d
}

/// Größere Datei, damit die Übertragung eine Weile läuft.
const BIG: usize = 40_000;

/// Info-Felder der von A gesendeten I-Frames (entpackt, wenn gepackt).
fn a_iframes(ev: &[Event], packed: bool) -> Vec<Vec<u8>> {
    ev.iter()
        .filter_map(|e| match e {
            Event::Monitor(m)
                if m.dir == Dir::Tx && m.summary.as_ref().is_some_and(|s| s.kind == "I") =>
            {
                // Adressen ohne Digipeater (14), Steuerfeld, PID.
                let info = m.raw[16..].to_vec();
                Some(if packed {
                    huffman::decompress(&info).unwrap_or(info)
                } else {
                    info
                })
            }
            _ => None,
        })
        .collect()
}

/// SI ging als eigener I-Frame mit genau `05 01` hinaus (nach dem Entpacken).
fn si_is_own_iframe(ev_a: &[Event], packed: bool) {
    let frames = a_iframes(ev_a, packed);
    assert!(
        frames.iter().any(|f| f == &SI),
        "kein I-Frame genau 05 01: {:?}",
        frames.iter().map(|f| f.len()).collect::<Vec<_>>()
    );
}

async fn until_running_b(p: &mut Pair, min_done: u64) -> Vec<Event> {
    let sb = p.sb;
    p.b.until("B läuft", |e| {
        matches!(e, Event::Transfer { id, transfer } if *id == sb
            && transfer.state == TransferState::Running && transfer.done >= min_done)
    })
    .await
}

/// Sendet `data` von A nach B und prüft beide Seiten; liefert A-Ereignisse.
async fn send_ok(p: &mut Pair, name: &str, data: &[u8], c: TxCompression) -> Vec<Event> {
    let src = p.src(name, data);
    assert_eq!(send_yapp(p, &src, c), Ok(CommandReply::None));
    let (sa, sb) = (p.sa, p.sb);
    let ev_b = p.b.until_end("Ende B", sb).await;
    let ev_a = p.a.until_end("Ende A", sa).await;
    assert_eq!(states(&ev_a, sa), FLOW, "A");
    assert_eq!(states(&ev_b, sb), FLOW, "B");
    let ta = transfers(&ev_a, sa).pop().unwrap();
    assert_eq!(ta.protocol, TransferProtocol::Yapp);
    assert_eq!(ta.direction, TransferDirection::Tx);
    assert_eq!(ta.message, None);
    assert_eq!(ta.done, ta.size);
    assert_eq!(ta.path, src.to_string_lossy());
    let json = serde_json::to_string(&ta).unwrap();
    assert!(json.contains(r#""protocol":"yapp""#), "{json}");
    let tb = transfers(&ev_b, sb).pop().unwrap();
    assert_eq!(tb.protocol, TransferProtocol::Yapp);
    // YAPP-C aktiv: B hat den Header mit Datum mit RT beantwortet.
    assert_eq!(tb.crc_ok, Some(true));
    assert_eq!(tb.size, ta.size);
    // Terminal von B: keine Binärdaten (nur die Schaltzeile bei //COMP).
    let want = if c == TxCompression::Huffman {
        "//COMP 1\n"
    } else {
        ""
    };
    assert_eq!(text(&ev_b, sb), want);
    ev_a
}

#[tokio::test]
async fn send_engine_to_engine() {
    let mut p = pair(27950, true, None).await;
    let data = tricky(5000);
    let ev_a = send_ok(&mut p, "daten.bin", &data, TxCompression::None).await;
    let (sa, sb) = (p.sa, p.sb);
    assert_eq!(std::fs::read(p.dl_b().join("daten.bin")).unwrap(), data);
    assert!(!p.dl_b().join("daten.bin.part").exists());
    si_is_own_iframe(&ev_a, false);
    // YAPP-C: jeder DT trägt die Prüfsumme, 250 Nutzbytes.
    let dts: Vec<Vec<u8>> = a_iframes(&ev_a, false)
        .into_iter()
        .filter(|f| f[0] == 0x02)
        .collect();
    assert_eq!(dts.len(), 20);
    assert_eq!(dts[0], build_dt(&data[..250], true));
    // Terminal von A: keine Binärdaten.
    assert_eq!(text(&ev_a, sa), "");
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
async fn send_with_huffman() {
    let mut p = pair(27952, true, None).await;
    let mut data = b"73 de OE2WAO, YAPP mit //COMP.\r\n".repeat(150);
    data[100..104].copy_from_slice(&[0x05, 0x01, 0x18, 0x06]);
    let ev_a = send_ok(&mut p, "komp.txt", &data, TxCompression::Huffman).await;
    let (sa, sb) = (p.sa, p.sb);
    assert_eq!(std::fs::read(p.dl_b().join("komp.txt")).unwrap(), data);
    si_is_own_iframe(&ev_a, true);
    // A schaltet //COMP nach dem Ende selbst wieder aus.
    if !ev_a
        .iter()
        .any(|e| matches!(e, Event::Compression { id, on: false, .. } if *id == sa))
    {
        p.a.until(
            "COMP aus",
            |e| matches!(e, Event::Compression { id, on: false, .. } if *id == sa),
        )
        .await;
    }
    // Danach geht Text lesbar hinüber.
    p.a.cmd(Command::Send {
        session: sa,
        text: "nachher\n".into(),
    })
    .unwrap();
    p.b.until(
        "Text",
        |e| matches!(e, Event::SessionData { id, text, .. } if *id == sb && text.contains("nachher")),
    )
    .await;
}

#[tokio::test]
async fn send_zip() {
    let mut p = pair(27954, true, None).await;
    let data = b"73 de OE2WAO, ein Text zum Packen.\r\n".repeat(150);
    send_ok(&mut p, "notiz.txt", &data, TxCompression::Zip).await;
    let path = p.dl_b().join("notiz.txt.zip");
    let mut ar = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
    let mut e = ar.by_index(0).unwrap();
    assert_eq!(e.name(), "notiz.txt");
    let mut back = Vec::new();
    e.read_to_end(&mut back).unwrap();
    assert_eq!(back, data);
}

#[tokio::test]
async fn send_resumes_after_receiver_abort() {
    let mut p = pair(27956, true, None).await;
    let data = tricky(BIG);
    let src = p.src("gross.bin", &data);
    send_yapp(&p, &src, TxCompression::None).unwrap();
    let (sa, sb) = (p.sa, p.sb);
    let mut ev_b = until_running_b(&mut p, 2500).await;
    p.b.cmd(Command::AbortTransfer {
        session: sb,
        direction: None,
    })
    .unwrap();
    ev_b.extend(p.b.until_end("B abgebrochen", sb).await);
    let tb = transfers(&ev_b, sb).pop().unwrap();
    assert_eq!(tb.state, TransferState::Aborted);
    assert!(tb.resumable);
    // A bekommt CN, antwortet CA und scheitert.
    let ev_a = p.a.until_end("A Ende", sa).await;
    let ta = transfers(&ev_a, sa).pop().unwrap();
    assert_eq!(ta.state, TransferState::Failed);
    assert!(
        ta.message.as_deref().unwrap().contains("Aborted by user"),
        "{ta:?}"
    );
    // B schluckt nachlaufende Blöcke, bis 5 s Ruhe ist.
    loop {
        let ev = p.b.collect_for(Duration::from_millis(1000)).await;
        if !ev
            .iter()
            .any(|e| matches!(e, Event::SessionStats { id, .. } if *id == sb))
        {
            break;
        }
    }
    tokio::time::sleep(Duration::from_millis(4600)).await;
    let part = p.dl_b().join("gross.bin.part");
    let have = std::fs::metadata(&part).unwrap().len();
    assert!(have >= 2500 && have < BIG as u64, "{have}");
    // Zweiter Versuch: B antwortet RE, A sendet ab dort.
    send_yapp(&p, &src, TxCompression::None).unwrap();
    ev_b.extend(p.b.until_end("Ende B", sb).await);
    let ev_a = p.a.until_end("Ende A", sa).await;
    let ta = transfers(&ev_a, sa);
    let first_run = ta
        .iter()
        .find(|t| t.state == TransferState::Running)
        .unwrap();
    assert_eq!(first_run.done, have, "fortgesetzt ab {have}");
    assert_eq!(ta.last().unwrap().state, TransferState::Done);
    let tb = transfers(&ev_b, sb).pop().unwrap();
    assert_eq!(tb.state, TransferState::Done);
    assert_eq!(tb.crc_ok, Some(true));
    assert_eq!(tb.name, "gross.bin");
    assert_eq!(std::fs::read(p.dl_b().join("gross.bin")).unwrap(), data);
    assert!(!part.exists());
    // Terminal von B: keine Binärdaten aus beiden Durchgängen.
    assert_eq!(text(&ev_b, sb), "");
}

#[tokio::test]
async fn disconnect_while_sending_fails_both() {
    let mut p = pair(27958, true, None).await;
    let data = tricky(BIG);
    let src = p.src("weg.bin", &data);
    send_yapp(&p, &src, TxCompression::None).unwrap();
    let (sa, sb) = (p.sa, p.sb);
    until_running_b(&mut p, 1).await;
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
    let have = std::fs::read(p.dl_b().join("weg.bin.part")).unwrap();
    assert!(!have.is_empty() && have.len() < BIG);
    assert_eq!(have, &data[..have.len()]);
    assert!(!p.dl_b().join("weg.bin").exists());
}
