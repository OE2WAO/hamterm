//! Sim-Tests: Sim als Bibliothek, davor eine Engine als Client (AXUDP auf
//! 127.0.0.1, Ports 474xx).

use std::path::{Path, PathBuf};
use std::time::Duration;

use hamterm_app::settings::{PortKind, PortSettings, Settings};
use hamterm_app::transfer::autobin::crc_thp;
use hamterm_app::transfer::didadit::md5_hex;
use hamterm_app::{
    start, Command, CommandReply, EngineHandle, Event, PortStatus, SessionId, TransferDirection,
    TransferInfo, TransferProtocol, TransferState, TxCompression,
};
use hamterm_ax25::{DisconnectReason, LinkParams};
use hamterm_sim::{run, SimConfig};
use hamterm_transport::PortId;
use tokio::sync::broadcast::{error::RecvError, Receiver};
use tokio::time::timeout;

const P1: PortId = PortId(1);
const W: Duration = Duration::from_secs(15);

struct Client {
    h: EngineHandle,
    rx: Receiver<Event>,
    id: SessionId,
    text: String,
    transfers: Vec<TransferInfo>,
}

fn sim_cfg(base: u16, loss: u8) -> SimConfig {
    SimConfig {
        call: "OE0SIM-8".into(),
        local_port: base,
        remote_host: "127.0.0.1".into(),
        remote_port: base + 1,
        loss_percent: loss,
        seed: Some(7),
    }
}

async fn client(base: u16, wait: Duration) -> Client {
    client_dl(base, wait, None).await
}

async fn client_dl(base: u16, wait: Duration, dl: Option<&Path>) -> Client {
    let mut s = Settings::default();
    if let Some(d) = dl {
        s.transfer.download_dir = d.to_string_lossy().into_owned();
    }
    s.ports.push(PortSettings {
        id: P1,
        name: "t".into(),
        enabled: true,
        kind: PortKind::Axudp {
            remote_host: "127.0.0.1".into(),
            remote_port: base,
            local_port: base + 1,
            keepalive: true,
        },
        link: LinkParams::default(),
        tx_charset: Default::default(),
    });
    s.set_single_call("OE2WAO", 1);
    let h = start(s);
    let mut rx = h.subscribe();
    timeout(wait, async {
        loop {
            match rx.recv().await {
                Ok(Event::Port {
                    status: PortStatus::Up,
                    ..
                }) => return,
                Err(RecvError::Closed) => panic!("Kanal zu"),
                _ => {}
            }
        }
    })
    .await
    .expect("Port bereit");
    let id = match h
        .command(Command::Connect {
            port: P1,
            profile: 1,
            remote: "OE0SIM-8".into(),
            via: vec![],
        })
        .unwrap()
    {
        CommandReply::Session(id) => id,
        r => panic!("{r:?}"),
    };
    Client {
        h,
        rx,
        id,
        text: String::new(),
        transfers: Vec::new(),
    }
}

impl Client {
    /// Wartet, bis der empfangene Text `needle` enthält.
    async fn expect_text(&mut self, needle: &str, wait: Duration) {
        let r = timeout(wait, async {
            while !self.text.contains(needle) {
                match self.rx.recv().await {
                    Ok(Event::SessionData { text, .. }) => self.text.push_str(&text),
                    Ok(Event::Transfer { transfer, .. }) => self.transfers.push(transfer),
                    Ok(_) | Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => panic!("Kanal zu"),
                }
            }
        })
        .await;
        assert!(
            r.is_ok(),
            "wartete auf {needle:?}, gesehen: {:?}",
            self.text
        );
    }

    fn send(&self, t: &str) {
        self.h
            .command(Command::Send {
                session: self.id,
                text: t.into(),
            })
            .unwrap();
    }
}

#[tokio::test]
async fn greeting_list_and_bye() {
    let _sim = run(sim_cfg(27400, 0)).unwrap();
    let mut c = client(27400, W).await;
    c.expect_text("(OE2WAO) OE0SIM-8 BBS >\n", W).await;
    assert!(c
        .text
        .contains("Hallo OE2WAO, willkommen in der Test-Mailbox OE0SIM-8."));

    c.text.clear();
    c.send("l\n");
    c.expect_text("BBS >\n", W).await;
    for nr in ["4711", "4712", "4713"] {
        assert!(c.text.contains(nr), "{nr} fehlt: {}", c.text);
    }

    c.send("B\n");
    let r = timeout(W, async {
        loop {
            match c.rx.recv().await {
                Ok(Event::SessionState {
                    reason: Some(r), ..
                }) => return Some(r),
                Err(RecvError::Closed) => return None,
                _ => {}
            }
        }
    })
    .await
    .expect("Trennung");
    assert_eq!(r, Some(DisconnectReason::Remote));
}

#[tokio::test]
async fn list_arrives_with_packet_loss() {
    let _sim = run(sim_cfg(27410, 20)).unwrap();
    let w = Duration::from_secs(90);
    let mut c = client(27410, w).await;
    c.expect_text("BBS >\n", w).await;
    c.text.clear();
    c.send("L\n");
    c.expect_text("BBS >\n", w).await;
    for nr in ["4711", "4712", "4713"] {
        assert!(c.text.contains(nr), "{nr} fehlt: {}", c.text);
    }
}

/// Alle üblichen Bind-Varianten (Windows erlaubt konkrete Adresse neben Wildcard).
fn port_free(p: u16) -> bool {
    std::net::UdpSocket::bind(("0.0.0.0", p)).is_ok()
        && std::net::UdpSocket::bind(("127.0.0.1", p)).is_ok()
}

#[tokio::test]
async fn drop_frees_ports() {
    for loss in [0u8, 20] {
        let base = 27420 + 4 * u16::from(loss > 0);
        let sim = run(sim_cfg(base, loss)).unwrap();
        // warten, bis die Engine den Port belegt hat (beim Relay sofort)
        for _ in 0..30 {
            if !port_free(base) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        drop(sim);
        let mut ok = false;
        for _ in 0..50 {
            if port_free(base) {
                ok = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(ok, "Port {base} nach drop nicht frei (loss {loss})");
    }
}

#[tokio::test]
async fn overlong_line_is_rejected() {
    let _sim = run(sim_cfg(27440, 0)).unwrap();
    let mut c = client(27440, W).await;
    c.expect_text("BBS >\n", W).await;
    c.text.clear();
    c.send(&"x".repeat(5000));
    c.expect_text("Zeile zu lang", W).await;
    // Rest der langen Zeile abschließen, dann muss die Sitzung normal weiterlaufen.
    c.send("y\n");
    c.expect_text("Unbekannter Befehl", W).await;
    c.text.clear();
    c.send("H\n");
    c.expect_text("Befehle:", W).await;
}

fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("hamterm-simtest-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

impl Client {
    /// Wartet auf eine Übertragung in Richtung `dir` im Zustand `state`.
    async fn expect_transfer(
        &mut self,
        dir: TransferDirection,
        state: TransferState,
    ) -> TransferInfo {
        let r = timeout(W, async {
            loop {
                if let Some(t) = self
                    .transfers
                    .iter()
                    .find(|t| t.direction == dir && t.state == state)
                {
                    return t.clone();
                }
                match self.rx.recv().await {
                    Ok(Event::SessionData { text, .. }) => self.text.push_str(&text),
                    Ok(Event::Transfer { transfer, .. }) => self.transfers.push(transfer),
                    Ok(_) | Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => panic!("Kanal zu"),
                }
            }
        })
        .await;
        r.unwrap_or_else(|_| panic!("keine Übertragung {dir:?}/{state:?}: {:?}", self.transfers))
    }
}

#[tokio::test]
async fn autobin_both_directions() {
    let dl = temp_dir("dl");
    let _sim = run(sim_cfg(27450, 0)).unwrap();
    let mut c = client_dl(27450, W, Some(&dl)).await;
    c.expect_text("BBS >\n", W).await;
    c.text.clear();
    c.send("H\n");
    c.expect_text("BIN (", W).await;

    // Sim -> Client: BIN
    c.text.clear();
    c.send("bin\n");
    let t = c
        .expect_transfer(TransferDirection::Rx, TransferState::Done)
        .await;
    assert_eq!(t.crc_ok, Some(true));
    let got = std::fs::read(&t.path).unwrap();
    assert_eq!(got.len(), 4096);
    assert_eq!(got[0], 0);
    assert_eq!(got[1], 7);
    assert!(got.windows(5).any(|w| w == b"#BIN#"));
    assert!(got.contains(&0x0D) && got.contains(&0x0A));
    let crc = crc_thp(0, &got);
    c.expect_text(&format!("BIN-TX OK {crc:05}/{crc:04X}h\n"), W)
        .await;
    c.expect_text("BBS >\n", W).await;

    // Client -> Sim: eigene Datei
    let mine = dl.join("mine.dat");
    let data: Vec<u8> = (0..3000u32).map(|i| (i * 13 % 251) as u8).collect();
    std::fs::write(&mine, &data).unwrap();
    c.text.clear();
    c.h.command(Command::SendFile {
        session: c.id,
        path: mine,
        compression: TxCompression::None,
        protocol: TransferProtocol::AutoBin,
    })
    .unwrap();
    let crc = crc_thp(0, &data);
    c.expect_text(&format!("BIN-RX OK {crc:05}/{crc:04X}h\n"), W)
        .await;
    c.expect_text("BBS >\n", W).await;
    drop(c);
    let _ = std::fs::remove_dir_all(&dl);
}

/// Senden mit //COMP: hamterm schaltet nach dem letzten Block selbst aus;
/// die Antwort der Sim (noch gepackt, bevor `//COMP 0` ankommt) muss
/// trotzdem lesbar ankommen.
#[tokio::test]
async fn autobin_huffman_upload_reply_is_readable() {
    let dl = temp_dir("dl-huff");
    let _sim = run(sim_cfg(27460, 0)).unwrap();
    let mut c = client_dl(27460, W, Some(&dl)).await;
    c.expect_text("BBS >\n", W).await;
    let mine = dl.join("text.txt");
    let data: Vec<u8> = b"73 de OE2WAO, Testtext fuer die Kompression.\r\n".repeat(120);
    std::fs::write(&mine, &data).unwrap();
    c.text.clear();
    c.h.command(Command::SendFile {
        session: c.id,
        path: mine,
        compression: TxCompression::Huffman,
        protocol: TransferProtocol::AutoBin,
    })
    .unwrap();
    let crc = crc_thp(0, &data);
    c.expect_text(&format!("BIN-RX OK {crc:05}/{crc:04X}h\n"), W)
        .await;
    c.expect_text("BBS >\n", W).await;
    // Danach geht normaler Text ungepackt in beide Richtungen.
    c.text.clear();
    c.send("H\n");
    c.expect_text("Befehle:", W).await;
    drop(c);
    let _ = std::fs::remove_dir_all(&dl);
}

#[tokio::test]
async fn sim_didadit_bin_sends_file_with_md5_ok() {
    let dl = temp_dir("dl-didadit");
    let _sim = run(sim_cfg(27470, 0)).unwrap();
    let mut c = client_dl(27470, W, Some(&dl)).await;
    c.expect_text("BBS >\n", W).await;
    c.text.clear();
    c.send("H\n");
    c.expect_text("ALTER BINMODE", W).await;
    c.text.clear();
    c.send("alter binmode didadit\n");
    c.expect_text("Binmode DIDADIT\n", W).await;
    c.expect_text("BBS >\n", W).await;
    c.text.clear();
    c.send("BIN\n");
    let t = c
        .expect_transfer(TransferDirection::Rx, TransferState::Done)
        .await;
    assert_eq!(t.protocol, TransferProtocol::Didadit);
    assert_eq!(t.crc_ok, Some(true));
    let got = std::fs::read(&t.path).unwrap();
    assert_eq!(got.len(), 4096);
    assert_eq!((got[0], got[1]), (0, 7));
    assert!(got.windows(5).any(|w| w == b"#BIN#"));
    let md5 = md5_hex(&got);
    c.expect_text(&format!("DIDADIT-TX OK {}, 4096 Bytes\n", &md5[..8]), W)
        .await;
    c.expect_text("BBS >\n", W).await;
    // Zurück auf AutoBIN.
    c.text.clear();
    c.send("A B AUTOBIN\n");
    c.expect_text("Binmode AUTOBIN\n", W).await;
    drop(c);
    let _ = std::fs::remove_dir_all(&dl);
}

#[tokio::test]
async fn sim_dput_accepts_upload_and_confirms() {
    let dl = temp_dir("dl-dput");
    let _sim = run(sim_cfg(27480, 0)).unwrap();
    let mut c = client_dl(27480, W, Some(&dl)).await;
    c.expect_text("BBS >\n", W).await;
    c.text.clear();
    c.send("dput\n");
    c.expect_text("Waiting for DIDADIT file\n", W).await;
    let mine = dl.join("hoch.dat");
    let data: Vec<u8> = (0..3000u32).map(|i| (i * 13 % 251) as u8).collect();
    std::fs::write(&mine, &data).unwrap();
    c.h.command(Command::SendFile {
        session: c.id,
        path: mine,
        compression: TxCompression::None,
        protocol: TransferProtocol::Didadit,
    })
    .unwrap();
    let t = c
        .expect_transfer(TransferDirection::Tx, TransferState::Done)
        .await;
    assert_eq!(t.protocol, TransferProtocol::Didadit);
    assert_eq!(t.done, 3000);
    let md5 = md5_hex(&data);
    c.expect_text(&format!("DIDADIT-RX OK {}, 3000 Bytes\n", &md5[..8]), W)
        .await;
    c.expect_text("BBS >\n", W).await;
    assert!(!c.text.contains("Unbekannter Befehl"), "{}", c.text);
    drop(c);
    let _ = std::fs::remove_dir_all(&dl);
}

#[tokio::test]
async fn sim_ygets_file_received_via_yapp() {
    let dl = temp_dir("dl-yget");
    let _sim = run(sim_cfg(27490, 0)).unwrap();
    let mut c = client_dl(27490, W, Some(&dl)).await;
    c.expect_text("BBS >\n", W).await;
    c.text.clear();
    c.send("H\n");
    c.expect_text("YGET", W).await;
    c.text.clear();
    c.send("yget test.bin\n");
    let t = c
        .expect_transfer(TransferDirection::Rx, TransferState::Done)
        .await;
    assert_eq!(t.protocol, TransferProtocol::Yapp);
    // YAPP-C: Header mit Datum, Prüfsummen geprüft, Größe stimmt.
    assert_eq!(t.crc_ok, Some(true));
    assert_eq!(t.name, "test.bin");
    let got = std::fs::read(&t.path).unwrap();
    assert_eq!(got.len(), 4096);
    assert_eq!((got[0], got[1]), (0, 7));
    assert!(got.windows(5).any(|w| w == b"#BIN#"));
    c.expect_text("YAPP-TX OK\n", W).await;
    c.expect_text("BBS >\n", W).await;
    // Keine Binärdaten im Terminal.
    assert!(!c.text.contains('\u{2405}'), "{:?}", c.text);
    drop(c);
    let _ = std::fs::remove_dir_all(&dl);
}

#[tokio::test]
async fn sim_yput_receives_upload() {
    let dl = temp_dir("dl-yput");
    let _sim = run(sim_cfg(27495, 0)).unwrap();
    let mut c = client_dl(27495, W, Some(&dl)).await;
    c.expect_text("BBS >\n", W).await;
    c.text.clear();
    c.send("YPUT test.bin\n");
    c.expect_text("Now waiting for YAPP-file test.bin\n", W)
        .await;
    let mine = dl.join("test.bin");
    let data: Vec<u8> = (0..3000u32).map(|i| (i * 13 % 251) as u8).collect();
    std::fs::write(&mine, &data).unwrap();
    c.h.command(Command::SendFile {
        session: c.id,
        path: mine,
        compression: TxCompression::None,
        protocol: TransferProtocol::Yapp,
    })
    .unwrap();
    let t = c
        .expect_transfer(TransferDirection::Tx, TransferState::Done)
        .await;
    assert_eq!(t.protocol, TransferProtocol::Yapp);
    assert_eq!(t.done, 3000);
    assert_eq!(t.message, None);
    c.expect_text("YAPP-RX OK\n", W).await;
    c.expect_text("BBS >\n", W).await;
    assert!(!c.text.contains("Unbekannter Befehl"), "{}", c.text);
    drop(c);
    let _ = std::fs::remove_dir_all(&dl);
}
