//! 7plus-Abzweig im Terminal zwischen zwei Engines über AXUDP auf
//! 127.0.0.1 (Ports 27960–27979). A sendet die Fixtures als Rohbytes
//! (`Command::SendRaw`, inkl. 0x80–0xFC), B erkennt, legt ab und setzt
//! zusammen. Download-Ordner je Test im Temp-Ordner.

mod common;

use std::time::Duration;

use common::{pair, Pair};
use hamterm_app::transfer::sevenplus_set::SevenPlusInfo;
use hamterm_app::{Command, CommandReply, Event, SessionId, TransferProtocol, TxCompression};

const HALLO: &[u8] = include_bytes!("fixtures/7plus/hallo.7pl");
const MULTI1: &[u8] = include_bytes!("fixtures/7plus/multi.p01");
const MULTI2: &[u8] = include_bytes!("fixtures/7plus/multi.p02");

fn sevenplus(ev: &[Event], sid: SessionId) -> Vec<SevenPlusInfo> {
    ev.iter()
        .filter_map(|e| match e {
            Event::SevenPlus { id, info } if *id == sid => Some(info.clone()),
            _ => None,
        })
        .collect()
}

fn text(ev: &[Event], sid: SessionId) -> String {
    ev.iter()
        .filter_map(|e| match e {
            Event::SessionData { id, text, .. } if *id == sid => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

/// Verbindung bereit für Rohdaten: A hat Bs Kennzeile erkannt und die eigene
/// in die Sendewarteschlange gestellt. Ohne dieses Warten kann sie unter Last
/// mitten in einen Teil geraten (z. B. nach dem ersten Byte von „ go_7+.“).
async fn ready(p: &mut Pair) {
    let sa = p.sa;
    p.a.until(
        "Kennzeile von B",
        move |e| matches!(e, Event::PeerDetected { id, .. } if *id == sa),
    )
    .await;
}

/// Jedes Stück ein eigener `SendRaw`.
fn send(p: &Pair, chunks: &[&[u8]]) {
    for d in chunks {
        p.a.cmd(Command::SendRaw {
            session: p.sa,
            data: d.to_vec(),
        })
        .unwrap();
    }
}

/// B wartet auf die Endzeile `ende` im Terminal (alles davor ist da).
async fn until_text(p: &mut Pair, needle: &str) -> Vec<Event> {
    let sb = p.sb;
    let mut seen = String::new();
    let n = needle.to_string();
    p.b.until(needle, move |e| {
        if let Event::SessionData { id, text, .. } = e {
            if *id == sb {
                seen.push_str(text);
            }
        }
        seen.contains(&n)
    })
    .await
}

/// Wie `until_text`, danach bis zum fertigen Satz (das Ereignis folgt dem
/// Text desselben Frames).
async fn until_done(p: &mut Pair, needle: &str) -> Vec<Event> {
    let mut ev = until_text(p, needle).await;
    let sb = p.sb;
    if !sevenplus(&ev, sb).iter().any(|i| i.complete) {
        // Bei Zeitüberschreitung zeigt die Ausgabe, was bis „ende“ ankam.
        println!(
            "bis {needle:?}: {:#?}\nText: {:?}",
            sevenplus(&ev, sb),
            text(&ev, sb)
        );
        ev.extend(
            p.b.until(
                "7plus fertig",
                |e| matches!(e, Event::SevenPlus { id, info } if *id == sb && info.complete),
            )
            .await,
        );
    }
    ev
}

fn check_multi_done(p: &Pair, ev: &[Event]) {
    let infos = sevenplus(ev, p.sb);
    assert_eq!(infos.len(), 2, "{infos:?}");
    assert_eq!((infos[0].part, infos[0].parts, infos[0].have), (1, 2, 1));
    assert!(!infos[0].complete);
    assert!(infos[1].complete, "{:?}", infos[1]);
    let path = infos[1].path.clone().unwrap();
    assert_eq!(
        std::path::Path::new(&path),
        p.dl_b().join("multi.bin").as_path()
    );
    assert_eq!(std::fs::read(&path).unwrap(), (0..200).collect::<Vec<u8>>());
    assert!(!p.dl_b().join("7plus").join("MULTI.BIN-200-2").exists());
    let t = text(ev, p.sb);
    assert!(
        t.contains("vorher") && t.contains("mitte") && t.contains("ende"),
        "{t}"
    );
    assert!(!t.contains("go_7+") && !t.contains("stop_7+"), "{t}");
}

#[tokio::test]
async fn parts_in_two_frames_assemble() {
    let mut p = pair(27960, true, None).await;
    ready(&mut p).await;
    assert!(MULTI1.iter().any(|&b| b >= 0x80));
    send(
        &p,
        &[
            &[b"vorher\r", MULTI1].concat(),
            &[b"mitte\r", MULTI2, b"ende\r"].concat(),
        ],
    );
    let ev = until_done(&mut p, "ende").await;
    check_multi_done(&p, &ev);
}

#[tokio::test]
async fn parts_split_bytewise_assemble() {
    let mut p = pair(27962, true, None).await;
    ready(&mut p).await;
    // Byteweise an den Grenzen (Startmuster, Zeilenende der Stopzeile),
    // dazwischen in 50-Byte-Stücken (jedes Stück ein eigener Frame; jede
    // Teilungsstelle prüft der Unit-Test von `Tap7`).
    let mut chunks: Vec<&[u8]> = vec![b"vorher\r"];
    for (part, after) in [(MULTI1, &b"mitte\r"[..]), (MULTI2, b"ende\r")] {
        let (head, rest) = part.split_at(12);
        let (mid, tail) = rest.split_at(rest.len() - 3);
        chunks.extend(head.chunks(1));
        chunks.extend(mid.chunks(50));
        chunks.extend(tail.chunks(1));
        chunks.push(after);
    }
    send(&p, &chunks);
    let ev = until_done(&mut p, "ende").await;
    check_multi_done(&p, &ev);
}

#[tokio::test]
async fn receive_off_keeps_text() {
    let mut p = pair(27964, false, None).await;
    ready(&mut p).await;
    send(&p, &[&[b"vorher\r", HALLO, b"ende\r"].concat()]);
    let ev = until_text(&mut p, "ende").await;
    assert!(sevenplus(&ev, p.sb).is_empty());
    let t = text(&ev, p.sb);
    assert!(t.contains(" go_7+. 001 of 001 HALLO.TXT"), "{t}");
    assert!(t.contains(" stop_7+. (HALLO.7PL)"), "{t}");
    assert!(!p.dl_b().join("7plus").exists());
    assert!(!p.dl_b().join("hallo.txt").exists());
}

#[tokio::test]
async fn not_scanned_during_autobin_receive() {
    let mut p = pair(27966, true, None).await;
    ready(&mut p).await;
    let data = [b"Bin\xe4r\r", HALLO, b"\r"].concat();
    let src = p.src("daten.bin", &data);
    assert_eq!(
        p.a.cmd(Command::SendFile {
            session: p.sa,
            path: src,
            compression: TxCompression::None,
            protocol: TransferProtocol::AutoBin,
        }),
        Ok(CommandReply::None)
    );
    let sb = p.sb;
    let ev = p.b.until_end("Ende B", sb).await;
    let more = p.b.collect_for(Duration::from_millis(300)).await;
    let all: Vec<Event> = ev.into_iter().chain(more).collect();
    assert!(sevenplus(&all, sb).is_empty());
    assert_eq!(std::fs::read(p.dl_b().join("daten.bin")).unwrap(), data);
    assert!(!p.dl_b().join("7plus").exists());
    assert!(!text(&all, sb).contains("go_7+"));
}
