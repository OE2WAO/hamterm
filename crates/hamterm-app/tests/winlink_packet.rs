//! Winlink über ein Packet-Gateway: `connect_gateway` baut über zwei
//! Engines (AXUDP auf 127.0.0.1) die Leitung zum Gateway auf – direkt oder
//! über einen Knoten –, danach läuft dieselbe B2F-Sitzung wie über Telnet.
//! Engine B spielt in einem Test-Thread „Knoten + Gateway“: Sie nimmt die
//! Verbindung an, beantwortet als Knoten `C OE2XZR-11` und spielt danach
//! den Gateway-Simulator (`CmsSim::gateway`) ab (Ports 28140–28159).

mod common;

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use common::{radio_link_params, settings, Radio, P1};
use hamterm_app::mail::radio::link::RadioError;
use hamterm_app::mail::radio::route::parse_route;
use hamterm_app::mail::winlink::b2f::{
    login_check, run_session_partial_with, Credentials, Exchange, SessionParams, PACKET_BLOCK_DATA,
};
use hamterm_app::mail::winlink::cmssim::{CmsSim, GatewaySim};
use hamterm_app::mail::winlink::link::{ByteLink, LinkError};
use hamterm_app::mail::winlink::message::{new_mid, WlMessage};
use hamterm_app::mail::winlink::packet::{connect_gateway, gateway_wait, route_hops};
use hamterm_app::mail::winlink::sync::{sync, sync_with};
use hamterm_app::mail::winlink::telnet::connect_cms;
use hamterm_app::store::mail::MailFolder;
use hamterm_app::store::Store;
use hamterm_app::{start_with, Command, EngineHandle, EngineOptions, Event, PortStatus, SessionId};
use tokio::sync::broadcast::{error::TryRecvError, Receiver};
use zeroize::Zeroizing;

const WAIT: Duration = Duration::from_secs(20);
const CALL: &str = "OE2WAO";
const PW: &str = "Geheim-123";
const GATEWAY: &str = "OE2XZR-11";

fn creds(pw: &str) -> Credentials {
    Credentials {
        call: CALL.into(),
        password: Zeroizing::new(pw.into()),
    }
}

/// Wartet (blockierend) auf ein Ereignis.
fn until(rx: &mut Receiver<Event>, what: &str, mut pred: impl FnMut(&Event) -> bool) -> Event {
    let end = Instant::now() + WAIT;
    while Instant::now() < end {
        match rx.try_recv() {
            Ok(e) if pred(&e) => return e,
            Ok(_) | Err(TryRecvError::Lagged(_)) => {}
            Err(TryRecvError::Empty) => std::thread::sleep(Duration::from_millis(5)),
            Err(TryRecvError::Closed) => panic!("Ereigniskanal geschlossen"),
        }
    }
    panic!("Zeitüberschreitung beim Warten auf {what}");
}

fn start(call: &str, ssid: u8, local: u16, remote: u16, tmp: &tempfile::TempDir) -> EngineHandle {
    start_link(call, ssid, local, remote, tmp, None)
}

/// Wie `start`, mit eigenen AX.25-Parametern (`None`: Vorgaben).
fn start_link(
    call: &str,
    ssid: u8,
    local: u16,
    remote: u16,
    tmp: &tempfile::TempDir,
    link: Option<hamterm_ax25::LinkParams>,
) -> EngineHandle {
    let mut s = settings(call, ssid, local, remote, &tmp.path().join(call));
    if let Some(l) = link {
        s.ports[0].link = l;
    }
    let h = start_with(s, EngineOptions::default());
    let mut rx = h.subscribe();
    until(&mut rx, "Port bereit", |e| {
        matches!(
            e,
            Event::Port {
                status: PortStatus::Up,
                ..
            }
        )
    });
    h
}

/// Verhalten der Gegenstelle B.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Peer {
    /// B ist selbst das Gateway.
    Gateway,
    /// B ist Knoten; `C OE2XZR-11` verbindet zum Gateway dahinter.
    Node,
    /// B ist Knoten; `C OE2XZR-11` meldet „Busy“.
    NodeBusy,
    /// B ist Knoten; auf `C OE2XZR-11` trennt er die Verbindung.
    NodeDrops,
}

/// Was der Knoten B gesehen hat.
#[derive(Default)]
struct Seen {
    lines: Vec<String>,
}

/// Startet B als „Knoten + Gateway“ in einem Thread. Das Gateway schweigt
/// nach dem Verbinden `silence` lang.
fn run_peer(
    b: EngineHandle,
    peer: Peer,
    sim: Arc<CmsSim>,
    silence: Duration,
    stop: Arc<AtomicBool>,
    seen: Arc<Mutex<Seen>>,
    gw_out: Arc<Mutex<Option<GatewaySim>>>,
) -> JoinHandle<()> {
    let mut rx = b.subscribe();
    std::thread::spawn(move || {
        let mut sid: Option<SessionId> = None;
        let mut gw: Option<GatewaySim> = None;
        let mut line = String::new();
        let send = |id: SessionId, data: Vec<u8>| {
            let _ = b.command(Command::SendRaw { session: id, data });
        };
        while !stop.load(Ordering::Relaxed) {
            // Ausgabe des Gateways weiterreichen.
            if let (Some(id), Some(g)) = (sid, gw.as_mut()) {
                loop {
                    match g.recv(Duration::ZERO) {
                        Ok(Some(d)) => send(id, d),
                        Ok(None) => break,
                        Err(_) => {
                            let _ = b.command(Command::Disconnect { session: id });
                            *gw_out.lock().unwrap() = gw.take();
                            break;
                        }
                    }
                }
            }
            let e = match rx.try_recv() {
                Ok(e) => e,
                Err(TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                }
                Err(TryRecvError::Lagged(_)) => panic!("B: Ereignisse verloren"),
                Err(TryRecvError::Closed) => return,
            };
            match e {
                Event::SessionOpened {
                    id, incoming: true, ..
                } => {
                    sid = Some(id);
                    b.command(Command::RawTap {
                        session: id,
                        on: true,
                    })
                    .unwrap();
                    if peer == Peer::Gateway {
                        gw = Some(sim.gateway(silence));
                    } else {
                        send(id, b"OE0NOD Testknoten\r=>".to_vec());
                    }
                }
                Event::SessionRaw { id, data } if Some(id) == sid => {
                    if let Some(g) = gw.as_mut() {
                        let _ = g.send(&data);
                        continue;
                    }
                    // Knoten: Zeilen sammeln.
                    line.extend(data.iter().map(|&c| c as char));
                    while let Some(i) = line.find('\r') {
                        let l: String = line.drain(..=i).collect();
                        let l = l.trim().to_string();
                        seen.lock().unwrap().lines.push(l.clone());
                        if !l.eq_ignore_ascii_case("c oe2xzr-11") {
                            send(id, b"=>".to_vec());
                            continue;
                        }
                        if peer == Peer::NodeDrops {
                            let _ = b.command(Command::Disconnect { session: id });
                            continue;
                        }
                        if peer == Peer::NodeBusy {
                            send(id, b"\r*** Busy from OE2XZR-11\r=>".to_vec());
                            continue;
                        }
                        send(id, b"*** connected to OE2XZR-11\r".to_vec());
                        gw = Some(sim.gateway(silence));
                    }
                }
                Event::SessionState {
                    id,
                    state: hamterm_ax25::LinkState::Disconnected,
                    ..
                } if Some(id) == sid => {
                    if let Some(g) = gw.take() {
                        *gw_out.lock().unwrap() = Some(g);
                    }
                }
                _ => {}
            }
        }
        if let Some(g) = gw.take() {
            *gw_out.lock().unwrap() = Some(g);
        }
    })
}

struct Rig {
    a: EngineHandle,
    sim: Arc<CmsSim>,
    stop: Arc<AtomicBool>,
    seen: Arc<Mutex<Seen>>,
    /// Gateway-Simulator nach dem Ende der Verbindung (Mitschrift).
    gw: Arc<Mutex<Option<GatewaySim>>>,
    peer: Option<JoinHandle<()>>,
    _tmp: tempfile::TempDir,
}

impl Rig {
    /// Wartet, bis B das Gateway nach dem Trennen abgelegt hat.
    fn gateway_done(&self) -> GatewaySim {
        let end = Instant::now() + WAIT;
        loop {
            if let Some(g) = self.gw.lock().unwrap().take() {
                return g;
            }
            assert!(Instant::now() < end, "Gateway nicht beendet");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.peer.take() {
            let _ = t.join();
        }
    }
}

/// A = OE2WAO (ohne SSID), B = `b_call`-`b_ssid` (Ports `base`, `base+1`).
fn rig(base: u16, b_call: &str, b_ssid: u8, peer: Peer, silence: Duration) -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let a = start(CALL, 0, base, base + 1, &tmp);
    let b = start(b_call, b_ssid, base + 1, base, &tmp);
    rig_with(tmp, a, b, peer, silence)
}

/// Wie `rig`, aber über eine nachgebildete Funkstrecke mit `bps`
/// (`common::Radio`, Ports `base` bis `base+3`); B ist das Gateway.
fn slow_rig(base: u16, bps: u32) -> (Rig, Radio) {
    let tmp = tempfile::tempdir().unwrap();
    let radio = Radio::start(base, bps, 0, 1, false);
    let link = Some(radio_link_params());
    let a = start_link(CALL, 0, base, base + 2, &tmp, link.clone());
    let b = start_link("OE2XZR", 11, base + 1, base + 3, &tmp, link);
    (rig_with(tmp, a, b, Peer::Gateway, Duration::ZERO), radio)
}

fn rig_with(
    tmp: tempfile::TempDir,
    a: EngineHandle,
    b: EngineHandle,
    peer: Peer,
    silence: Duration,
) -> Rig {
    let (sim, _) = CmsSim::start();
    sim.add_account(CALL, PW);
    let sim = Arc::new(sim);
    let stop = Arc::new(AtomicBool::new(false));
    let seen = Arc::new(Mutex::new(Seen::default()));
    let gw = Arc::new(Mutex::new(None));
    let peer = run_peer(
        b,
        peer,
        sim.clone(),
        silence,
        stop.clone(),
        seen.clone(),
        gw.clone(),
    );
    Rig {
        a,
        sim,
        stop,
        seen,
        gw,
        peer: Some(peer),
        _tmp: tmp,
    }
}

fn store() -> (tempfile::TempDir, Store) {
    let d = tempfile::tempdir().unwrap();
    let s = Store::open(&d.path().join("hamterm.db")).unwrap();
    (d, s)
}

/// Nachricht im Postfach des Simulators.
fn incoming(mid: &str, subject: &str) -> WlMessage {
    WlMessage {
        mid: mid.into(),
        date_ms: 1_764_999_960_000,
        msg_type: "Private".into(),
        from: "OE1ABC".into(),
        to: vec![CALL.into()],
        cc: vec![],
        subject: subject.into(),
        mbo: "OE1ABC".into(),
        body: b"Hallo ueber das Gateway\r\n".to_vec(),
        files: vec![],
    }
}

/// Mail in den Winlink-Postausgang; `noise` Bytes schwer packbarer Text
/// (für mehrere volle Blöcke).
fn queue(s: &Store, subject: &str, noise: usize) -> String {
    let mid = new_mid();
    let mut x: u32 = 0x1234_5678;
    let text: String = (0..noise)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (b'!' + ((x >> 24) % 90) as u8) as char
        })
        .collect();
    let raw = format!(
        "From: {CALL}\nTo: OE1ABC\nSubject: {subject}\nMIME-Version: 1.0\n\
         Content-Type: text/plain; charset=utf-8\n\nText für {subject}\n{text}\n"
    );
    s.winlink_of(CALL)
        .queue_mime("OE1ABC", subject, raw.as_bytes(), &mid)
        .unwrap();
    mid
}

/// Abgleich über `via` zum Gateway; prüft Mail hin und zurück.
fn sync_over(rig: &Rig, via: &str, noise: usize) {
    rig.sim
        .deliver(CALL, incoming("GATEWAY00001", "Vom Gateway"));
    let (_d, s) = store();
    let mid = queue(&s, "Über Packet", noise);
    let route = parse_route(via, GATEWAY).unwrap();
    let abort = AtomicBool::new(false);
    let early = std::cell::Cell::new(None);
    let mut link = connect_gateway(
        &rig.a,
        P1,
        1,
        &route,
        &abort,
        &|id| early.set(Some(id)),
        None,
    )
    .expect("Gateway erreicht");
    assert_eq!(early.get(), Some(link.session()));
    let params = SessionParams::packet(gateway_wait(1200, route_hops(&route)));
    let rep = sync_with(&s, CALL, &creds(PW), &mut link, &params);
    assert_eq!(rep.error, None, "{rep:?}");
    assert_eq!((rep.sent, rep.received), (1, 1), "{rep:?}");
    let got = rig.sim.received(CALL);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].mid, mid);
    let inbox = s.winlink_of(CALL).list(MailFolder::Inbox, "", 50).unwrap();
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].subject, "Vom Gateway");
    assert_eq!(rig.sim.pending(CALL), 0);
    // `;PR:`-Wert nie in der Diagnose.
    assert!(
        rep.log.iter().any(|l| l.starts_with("> ;PR:")),
        "{:?}",
        rep.log
    );
    assert!(!rep.log.join("\n").contains(PW));
}

#[test]
fn direct_gateway_sync() {
    let rig = rig(28140, "OE2XZR", 11, Peer::Gateway, Duration::ZERO);
    sync_over(&rig, "", 100);
}

#[test]
fn gateway_via_node_sync() {
    let rig = rig(28142, "OE0NOD", 0, Peer::Node, Duration::ZERO);
    sync_over(&rig, "OE0NOD", 100);
    let lines = rig.seen.lock().unwrap().lines.clone();
    assert_eq!(lines, vec!["C OE2XZR-11".to_string()]);
}

/// Review-Schwerpunkt 2: Knoten meldet „Busy“ → klarer Fehler, keine
/// B2F-Sitzung.
#[test]
fn node_reports_failure_is_clear_error() {
    let rig = rig(28144, "OE0NOD", 0, Peer::NodeBusy, Duration::ZERO);
    let route = parse_route("OE0NOD", GATEWAY).unwrap();
    let abort = AtomicBool::new(false);
    let err = connect_gateway(&rig.a, P1, 1, &route, &abort, &|_| {}, None)
        .err()
        .expect("Fehler erwartet");
    assert!(matches!(err, RadioError::Gateway(_)), "{err:?}");
    let text = err.to_string();
    assert!(text.starts_with("Gateway nicht erreicht"), "{text}");
    assert!(
        text.contains("OE2XZR-11") && text.contains("Busy"),
        "{text}"
    );
    // Keine Sitzung beim Simulator.
    assert!(rig.gw.lock().unwrap().is_none());
    assert!(rig.sim.received(CALL).is_empty());
}

/// Trennt der Knoten nach dem Verbinden (statt zum Gateway weiterzuleiten),
/// nennt der Fehler Knoten und Gateway (nicht „keine Verbindung zu
/// <Knoten>“, die Verbindung zum Knoten stand ja).
#[test]
fn node_disconnect_names_gateway() {
    let rig = rig(28152, "OE0NOD", 0, Peer::NodeDrops, Duration::ZERO);
    let route = parse_route("OE0NOD", GATEWAY).unwrap();
    let abort = AtomicBool::new(false);
    let err = connect_gateway(&rig.a, P1, 1, &route, &abort, &|_| {}, None)
        .err()
        .expect("Fehler erwartet");
    assert_eq!(
        err.to_string(),
        "Gateway nicht erreicht: Knoten OE0NOD erreichte OE2XZR-11 nicht (Verbindung getrennt)"
    );
    assert!(rig.gw.lock().unwrap().is_none());
}

/// Review-Vorgabe „rein“: Vor der SID des Gateways sendet hamterm nichts;
/// die ersten Bytes sind der B2F-Handshake (`;FW:` mit Rufzeichen, dann
/// die eigene SID).
#[test]
fn nothing_sent_before_sid() {
    let rig = rig(28146, "OE2XZR", 11, Peer::Gateway, Duration::from_secs(1));
    let route = parse_route("", GATEWAY).unwrap();
    let abort = AtomicBool::new(false);
    let mut link = connect_gateway(&rig.a, P1, 1, &route, &abort, &|_| {}, None).unwrap();
    let r = hamterm_app::mail::winlink::sync::check_account_with(
        &creds(PW),
        &mut link,
        gateway_wait(1200, 0),
    );
    assert_eq!(r, Ok(()));
    let gw = rig.gateway_done();
    assert!(gw.early().is_empty(), "vor der SID: {:?}", gw.early());
    let got = String::from_utf8_lossy(&gw.received()).into_owned();
    let mut lines = got.split('\r');
    assert_eq!(lines.next(), Some(";FW: OE2WAO"), "{got:?}");
    let sid = lines.next().unwrap_or_default();
    assert!(
        sid.starts_with("[hamterm-") && sid.ends_with("-B2FHM$]"),
        "{got:?}"
    );
}

/// Review-Schwerpunkt 1: Das Gateway schweigt nach dem Verbinden einige
/// Sekunden und sendet dann erst Leerzeile und SID – kein Abbruch.
#[test]
fn gateway_silence_within_wait_is_ok() {
    let rig = rig(28148, "OE2XZR", 11, Peer::Gateway, Duration::from_secs(3));
    let route = parse_route("", GATEWAY).unwrap();
    let abort = AtomicBool::new(false);
    let t0 = Instant::now();
    let mut link = connect_gateway(&rig.a, P1, 1, &route, &abort, &|_| {}, None).unwrap();
    let r = hamterm_app::mail::winlink::sync::check_account_with(
        &creds(PW),
        &mut link,
        gateway_wait(1200, 0),
    );
    assert_eq!(r, Ok(()));
    assert!(t0.elapsed() >= Duration::from_secs(3), "{:?}", t0.elapsed());
}

#[test]
fn packet_blocks_are_125_bytes() {
    let rig = rig(28150, "OE2XZR", 11, Peer::Gateway, Duration::ZERO);
    sync_over(&rig, "", 2000);
    let sizes = rig.sim.block_sizes();
    assert!(sizes.len() > 2, "{sizes:?}");
    assert_eq!(sizes.iter().max(), Some(&PACKET_BLOCK_DATA));
    assert_eq!(PACKET_BLOCK_DATA, 125);
}

/// W1 unverändert: über Telnet bleiben es 250 Byte je Stück.
#[test]
fn telnet_blocks_stay_250() {
    let (sim, port) = CmsSim::start();
    sim.add_account(CALL, PW);
    let (_d, s) = store();
    queue(&s, "Über Telnet", 2000);
    let mut link = connect_cms("127.0.0.1", port, CALL, Duration::from_secs(5)).unwrap();
    let rep = sync(&s, CALL, &creds(PW), &mut link);
    assert_eq!(rep.error, None, "{rep:?}");
    assert_eq!(rep.sent, 1);
    let sizes = sim.block_sizes();
    assert!(sizes.len() > 1, "{sizes:?}");
    assert_eq!(sizes.iter().max(), Some(&250));
}

#[test]
fn gateway_wait_rule() {
    // Mindestens 300 s je Warten; bei 1200/9600 Bd und bis zu 2 Schritten
    // bleibt es dabei.
    for baud in [1200, 9600] {
        for hops in [0, 2] {
            assert_eq!(gateway_wait(baud, hops), Duration::from_secs(300));
        }
    }
    // Ohne Datenrate: wie 1200 Bd.
    assert_eq!(gateway_wait(0, 2), gateway_wait(1200, 2));
    // Langsame Strecke mit vielen Schritten: die Blockzeit zählt.
    let slow = gateway_wait(300, 20);
    assert!(slow > Duration::from_secs(300), "{slow:?}");
    assert!(gateway_wait(300, 21) > slow);
    assert_eq!(route_hops(&parse_route("", GATEWAY).unwrap()), 0);
    assert_eq!(
        route_hops(&parse_route("V OE0DIG, OE0NOD", GATEWAY).unwrap()),
        2
    );
}

/// Bereinigter Mitschnitt am echten Gateway (OE2XZR-11, 13.12.2026):
/// `\r\n`, SID, `;PQ:`, `CMS>` je als eigener I-Frame.
#[test]
fn fixture_gateway_handshake_parses() {
    let chunks: Vec<Vec<u8>> = include_str!("fixtures/winlink-gateway-handshake.hex")
        .lines()
        .filter_map(|l| l.strip_prefix("RX "))
        .filter_map(|h| {
            let raw: Vec<u8> = (0..h.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap())
                .collect();
            let f = hamterm_ax25::Frame::decode(&hamterm_transport::decode(&raw).ok()?).ok()?;
            (!f.info.is_empty()).then_some(f.info)
        })
        .collect();
    assert_eq!(chunks.len(), 4, "{chunks:?}");
    assert_eq!(chunks[0], b"\r\n");
    assert_eq!(chunks[3], b"CMS>\r");
    let mut link = Script {
        incoming: chunks.into_iter().chain([b"FQ\r".to_vec()]).collect(),
        sent: Vec::new(),
    };
    assert_eq!(
        login_check(&mut link, &creds(PW), "[hamterm-0.9.1-B2FHM$]"),
        Ok(())
    );
    let sent = String::from_utf8_lossy(&link.sent).into_owned();
    assert!(
        sent.starts_with(";FW: OE2WAO\r[hamterm-0.9.1-B2FHM$]\r;PR: "),
        "{sent}"
    );
    // Antwort auf die Herausforderung aus dem Mitschnitt.
    let pr = hamterm_app::mail::winlink::b2f::secure_login_response("37666214", PW);
    assert!(sent.contains(&format!(";PR: {pr}\r")), "{sent}");
    // Dieselbe Sitzung mit den Packet-Parametern (Handshake gleich).
    let mut link = Script {
        incoming: [
            &b"\r\n"[..],
            b"[WL2K-5.0-B2FWIHJM$]\r",
            b";PQ: 37666214\r",
            b"CMS>\r",
            b"FQ\r",
        ]
        .iter()
        .map(|c| c.to_vec())
        .collect(),
        sent: Vec::new(),
    };
    let (_, err) = run_session_partial_with(
        &mut link,
        &creds(PW),
        Exchange::default(),
        &HashSet::new(),
        "[hamterm-0.9.1-B2FHM$]",
        &SessionParams::packet(gateway_wait(1200, 0)),
    );
    assert_eq!(err, None);
}

/// Spielt vorbereitete Stücke ab.
struct Script {
    incoming: std::collections::VecDeque<Vec<u8>>,
    sent: Vec<u8>,
}

impl ByteLink for Script {
    fn send(&mut self, data: &[u8]) -> Result<(), LinkError> {
        self.sent.extend_from_slice(data);
        Ok(())
    }
    fn recv(&mut self, _wait: Duration) -> Result<Option<Vec<u8>>, LinkError> {
        self.incoming.pop_front().map(Some).ok_or(LinkError::Closed)
    }
    fn close(&mut self) {}
}

/// Review W2a F1: Große Mail über eine langsame Strecke. `SendRaw` stellt
/// die Blöcke nur in die Warteschlange; das Gateway antwortet erst nach
/// dem letzten Block. Die Wartezeit je Antwort (hier 2 s statt 300 s) darf
/// erst zählen, wenn alles Gesendete bestätigt ist – sonst scheitert jede
/// Mail, deren Aussendung länger dauert, an der Frist.
#[test]
fn slow_link_large_mail_waits_for_delivery() {
    // 9600 bit/s: etwa 1 KB/s auf der Strecke.
    let (rig, radio) = slow_rig(28154, 9600);
    let (_d, s) = store();
    let mid = queue(&s, "Große Mail", 6000);
    let route = parse_route("", GATEWAY).unwrap();
    let abort = AtomicBool::new(false);
    let mut link = connect_gateway(&rig.a, P1, 1, &route, &abort, &|_| {}, None).unwrap();
    let wait = Duration::from_secs(2);
    let t0 = radio.now();
    let rep = sync_with(
        &s,
        CALL,
        &creds(PW),
        &mut link,
        &SessionParams::packet(wait),
    );
    let took = radio.now() - t0;
    assert_eq!(rep.error, None, "{rep:?}");
    assert_eq!(rep.sent, 1, "{rep:?}");
    let got = rig.sim.received(CALL);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].mid, mid);
    // Die Aussendung dauerte deutlich länger als die Frist je Antwort.
    assert!(took > wait * 2, "{took:?}");
    assert!(s
        .winlink_of(CALL)
        .list(MailFolder::Outbox, "", 50)
        .unwrap()
        .is_empty());
}

/// Review W2a F1: Abbruch während des Verbindungsaufbaus (das Gateway
/// antwortet nicht) → `Aborted`, keine B2F-Sitzung, Postausgang unverändert.
#[test]
fn abort_during_connect_is_abort() {
    let tmp = tempfile::tempdir().unwrap();
    // Gegenüber (Port 28159) lauscht niemand: SABM bleibt unbeantwortet.
    let a = start(CALL, 0, 28158, 28159, &tmp);
    let (sim, _) = CmsSim::start();
    sim.add_account(CALL, PW);
    let (_d, s) = store();
    queue(&s, "Bleibt liegen", 100);
    let route = parse_route("", GATEWAY).unwrap();
    let abort = Arc::new(AtomicBool::new(false));
    let flag = abort.clone();
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(800));
        flag.store(true, Ordering::Relaxed);
    });
    let session = std::cell::Cell::new(None);
    let t0 = Instant::now();
    let err = connect_gateway(&a, P1, 1, &route, &abort, &|id| session.set(Some(id)), None)
        .err()
        .expect("Abbruch erwartet");
    t.join().unwrap();
    assert!(matches!(err, RadioError::Aborted), "{err:?}");
    assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
    // Sitzung wurde angelegt (Tab), aber nie eine B2F-Sitzung.
    assert!(session.get().is_some());
    assert!(sim.received(CALL).is_empty());
    let out = s.winlink_of(CALL).list(MailFolder::Outbox, "", 50).unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].subject, "Bleibt liegen");
}

/// „Abbrechen“ mitten in einer großen Mail auf langsamer Strecke: hamterm
/// trennt sofort, statt bis zu 30 s lang den Rest zu senden.
#[test]
fn abort_during_large_block_disconnects_at_once() {
    let (rig, _radio) = slow_rig(28190, 1200);
    let (_d, s) = store();
    queue(&s, "Wird abgebrochen", 6000);
    let route = parse_route("", GATEWAY).unwrap();
    let abort = Arc::new(AtomicBool::new(false));
    let mut link = connect_gateway(&rig.a, P1, 1, &route, &abort, &|_| {}, None).unwrap();
    let mut rx = rig.a.subscribe();
    let sid = link.session();
    let flag = abort.clone();
    // Abbruch, sobald der erste Block auf der Strecke ist und viel aussteht.
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(8));
        flag.store(true, Ordering::Relaxed);
        Instant::now()
    });
    let rep = sync_with(
        &s,
        CALL,
        &creds(PW),
        &mut link,
        &SessionParams::packet(Duration::from_secs(60)),
    );
    let ended = Instant::now();
    let aborted = t.join().unwrap();
    assert!(rep.error.is_some(), "{rep:?}");
    assert_eq!(rep.sent, 0, "{rep:?}");
    let late = ended.saturating_duration_since(aborted);
    assert!(late < Duration::from_secs(3), "{late:?}");
    until(&mut rx, "getrennt", |e| {
        matches!(e, Event::SessionState { id, state, .. }
            if *id == sid && *state == hamterm_ax25::LinkState::Disconnected)
    });
    let out = s.winlink_of(CALL).list(MailFolder::Outbox, "", 50).unwrap();
    assert_eq!(out.len(), 1);
}
