//! Regressionstest gegen einen echten hamterm-0.1.0-Mitschnitt über HAMNET
//! (AXUDP zum XNet-Digi OE2XZR, weiter zur OpenBCM OE2XZR-8).
//!
//! Erzeugt mit `tools/pcap_to_fixture.py`; private Inhalte (Passwort-Abfrage
//! und -Antwort, Postfach, Mails, Infoseite) sind durch `x` ersetzt. Format je
//! Zeile `TX|RX <hex>`, Nutzlast = AX.25-Frame + FCS.
//!
//! Inhalt: drei Sitzungen.
//! 1. OE2WAO ↔ OE2XZR: Begrüßung, `m` (weiter zur Mailbox), Login, `L`,
//!    `R 114`, `B` (zurück zum Digi), am Ende T3-Abfrage RR P / RR F.
//! 2. OE2WAO-1 ↔ OE2XZR (automatische SSID, Sitzung 1 läuft noch): `i`,
//!    dann eigenes Trennen DISC / UA.
//! 3. OE2WAO → XXXXXX: SABM ohne Antwort, Aufbau per TRENNEN abgebrochen
//!    (ein DISC, keine Wiederholungen).

use hamterm_ax25::callsign::Callsign;
use hamterm_ax25::frame::{Control, Frame};
use hamterm_ax25::link::{Link, LinkOutput, LinkParams, LinkState};
use hamterm_transport::axudp;

struct Pkt {
    tx: bool,
    frame: Frame,
}

fn unhex(s: &str) -> Vec<u8> {
    assert!(s.len().is_multiple_of(2));
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn load() -> Vec<Pkt> {
    include_str!("fixtures/xnet-bcm-session.hex")
        .lines()
        .filter(|l| !l.trim().is_empty())
        .enumerate()
        .map(|(i, l)| {
            let (dir, hex) = l.split_once(' ').expect("Zeile: TX|RX <hex>");
            let raw = axudp::decode(&unhex(hex))
                .unwrap_or_else(|e| panic!("Frame {}: AXUDP {e:?}", i + 1));
            let frame =
                Frame::decode(&raw).unwrap_or_else(|e| panic!("Frame {}: AX.25 {e}", i + 1));
            Pkt {
                tx: dir == "TX",
                frame,
            }
        })
        .collect()
}

fn call(s: &str) -> Callsign {
    Callsign::parse(s).unwrap()
}

/// Frames einer Sitzung (eigenes Rufzeichen, Gegenstelle), in Reihenfolge.
fn session<'a>(p: &'a [Pkt], me: &str, peer: &str) -> Vec<&'a Pkt> {
    let (me, peer) = (call(me), call(peer));
    p.iter()
        .filter(|x| {
            let a = &x.frame.addr;
            (x.tx && a.src == me && a.dest == peer) || (!x.tx && a.src == peer && a.dest == me)
        })
        .collect()
}

#[test]
fn capture_decodes() {
    let p = load();
    assert_eq!(p.len(), 52);
    assert_eq!(session(&p, "OE2WAO", "OE2XZR").len(), 33);
    assert_eq!(session(&p, "OE2WAO-1", "OE2XZR").len(), 17);
    assert_eq!(session(&p, "OE2WAO", "XXXXXX").len(), 2);

    let s1 = session(&p, "OE2WAO", "OE2XZR");
    assert!(s1[0].frame.info.is_empty());
    assert!(matches!(s1[0].frame.control, Control::SABM { p: true }));
    assert!(matches!(s1[1].frame.control, Control::UA { f: true }));
    assert!(s1[2].frame.info.starts_with(b"(X)NET/LINUX V1.39"));

    // Abbruch im Aufbau: genau ein SABM, dann genau ein DISC.
    let s3 = session(&p, "OE2WAO", "XXXXXX");
    assert!(matches!(s3[0].frame.control, Control::SABM { .. }));
    assert!(matches!(s3[1].frame.control, Control::DISC { .. }));
}

/// Spielt die Frames der Gegenstelle in den eigenen AX.25-Kern ein und
/// verlangt, dass er genau die aufgezeichneten Frames sendet.
///
/// Eigene Aktionen werden aus dem Mitschnitt abgeleitet: Erwartet der
/// Mitschnitt einen Frame, den der Kern noch nicht gesendet hat, ist es ein
/// SABM (verbinden), ein I-Frame (Text senden), ein DISC (trennen) oder ein
/// Timer-Frame (Zeit bis zum nächsten Timer vorstellen).
fn replay(me: &str, peer: &str, end: LinkState) {
    let p = load();
    let frames = session(&p, me, peer);
    let mut link = Link::new(call(me), call(peer), vec![], LinkParams::default());
    let mut now = 1_000u64;
    let mut sent: std::collections::VecDeque<Frame> = Default::default();
    let take = |out: Vec<LinkOutput>, sent: &mut std::collections::VecDeque<Frame>| {
        for o in out {
            if let LinkOutput::Transmit(f) = o {
                sent.push_back(f);
            }
        }
    };

    for (k, x) in frames.iter().enumerate() {
        if !x.tx {
            assert!(
                sent.is_empty(),
                "{me}>{peer} Frame {k}: unerwartet gesendet {:?}",
                sent.front().map(|f| f.control)
            );
            now += 10;
            let out = link.receive(&x.frame, now);
            take(out, &mut sent);
            continue;
        }
        if sent.is_empty() {
            let out = match x.frame.control {
                Control::SABM { .. } => link.connect(now),
                Control::DISC { .. } => link.disconnect(now),
                Control::I { .. } => link.send(&x.frame.info, now).1,
                _ => {
                    now = link
                        .next_deadline()
                        .unwrap_or_else(|| panic!("{me}>{peer} Frame {k}: kein Timer"));
                    link.tick(now)
                }
            };
            take(out, &mut sent);
        }
        let got = sent
            .pop_front()
            .unwrap_or_else(|| panic!("{me}>{peer} Frame {k}: nichts gesendet"));
        assert_eq!(got, x.frame, "{me}>{peer} Frame {k}");
    }
    assert!(sent.is_empty(), "{me}>{peer}: zusätzlich gesendet");
    assert_eq!(link.state(), end, "{me}>{peer}: Endzustand");
    if end == LinkState::Disconnected {
        // Getrennt heißt: kein Timer mehr, also auch keine Wiederholungen.
        assert_eq!(link.next_deadline(), None, "{me}>{peer}: Timer läuft noch");
    }
}

#[test]
fn replay_bbs_session() {
    replay("OE2WAO", "OE2XZR", LinkState::Connected);
}

#[test]
fn replay_second_ssid_session() {
    replay("OE2WAO-1", "OE2XZR", LinkState::Disconnected);
}

#[test]
fn replay_aborted_connect() {
    replay("OE2WAO", "XXXXXX", LinkState::Disconnected);
}
