//! Regressionstest gegen einen echten Mitschnitt vom OE5DXL-udphub.
//!
//! Die Fixture ist bereinigt (siehe `tools/sanitize_hub_capture.py`): Format je
//! Zeile `TX|RX <hex>`, Nutzlast = AX.25-Frame + FCS. Die Sequenz beginnt
//! mitten in einer Sitzung.

use hamterm_ax25::frame::{Control, Frame};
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
    include_str!("fixtures/hub-capture.hex")
        .lines()
        .filter(|l| !l.trim().is_empty())
        .enumerate()
        .map(|(i, l)| {
            let (dir, hex) = l.split_once(' ').expect("Zeile: TX|RX <hex>");
            let raw = axudp::decode(&unhex(hex))
                .unwrap_or_else(|e| panic!("Datagramm {}: AXUDP {e:?}", i + 1));
            let frame =
                Frame::decode(&raw).unwrap_or_else(|e| panic!("Datagramm {}: AX.25 {e}", i + 1));
            Pkt {
                tx: dir == "TX",
                frame,
            }
        })
        .collect()
}

fn find(
    p: &[Pkt],
    from: usize,
    tx: bool,
    src: &str,
    dst: &str,
    f: impl Fn(&Control) -> bool,
) -> usize {
    (from..p.len())
        .find(|&i| {
            let s = p[i].frame.summary();
            p[i].tx == tx && s.src == src && s.dst == dst && f(&p[i].frame.control)
        })
        .unwrap_or_else(|| panic!("nicht gefunden: {src}>{dst} ab {from}"))
}

#[test]
fn capture_decodes() {
    let p = load();
    assert_eq!(p.len(), 48);

    // SABM -> UA an OE2XZR, OE2XZR-8 und OE5DXL, in dieser Reihenfolge.
    let mut at = 0;
    for (me, hub) in [
        ("OE2WAO-5", "OE2XZR"),
        ("OE2WAO-4", "OE2XZR-8"),
        ("OE2WAO-4", "OE5DXL"),
    ] {
        let s = find(&p, at, true, me, hub, |c| matches!(c, Control::SABM { .. }));
        let u = find(&p, s + 1, false, hub, me, |c| {
            matches!(c, Control::UA { .. })
        });
        assert_eq!(u, s + 1, "UA direkt nach SABM an {hub}");
        at = u + 1;
    }
    let sabm_bbs = find(&p, 0, true, "OE2WAO-4", "OE2XZR-8", |c| {
        matches!(c, Control::SABM { .. })
    });
    let sabm_dxl = find(&p, 0, true, "OE2WAO-4", "OE5DXL", |c| {
        matches!(c, Control::SABM { .. })
    });
    assert!(sabm_bbs < sabm_dxl);

    // Textframe an OE5DXL.
    let k = p
        .iter()
        .position(|x| x.tx && x.frame.info == b"kurzer test\r")
        .expect("I-Frame 'kurzer test'");
    assert!(matches!(p[k].frame.control, Control::I { .. }));
    assert_eq!(p[k].frame.summary().dst, "OE5DXL");
    assert!(k > sabm_dxl);

    // RX DISC, RX DISC, TX DM.
    let d1 = find(&p, 0, false, "OE2XZR", "OE2WAO-5", |c| {
        matches!(c, Control::DISC { .. })
    });
    let d2 = (d1 + 1..p.len())
        .find(|&i| !p[i].tx && matches!(p[i].frame.control, Control::DISC { .. }))
        .expect("zweites DISC");
    assert_eq!(d2, d1 + 1);
    assert!(p[d2 + 1].tx && matches!(p[d2 + 1].frame.control, Control::DM { .. }));

    // Letztes Datagramm: UA vom Hub nach unserem DISC.
    let last = p.last().unwrap();
    assert!(!last.tx && matches!(last.frame.control, Control::UA { .. }));
    let n = p.len();
    assert!(p[n - 2].tx && matches!(p[n - 2].frame.control, Control::DISC { .. }));
}
