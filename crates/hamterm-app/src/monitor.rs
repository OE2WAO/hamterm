//! Monitor-Einträge: jeder gesendete und empfangene Frame sowie
//! Diagnosemeldungen (Link-Debug, verworfene Datagramme, Portfehler).

use hamterm_ax25::{Control, Frame, FrameSummary};
use hamterm_transport::PortId;
use serde::{Deserialize, Serialize};

use crate::hmode::frame as hframe;
use crate::text;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Dir {
    Tx,
    Rx,
    Debug,
}

/// Verweis eines empfangenen Frames auf den APRS-Spurpunkt, der aus ihm
/// entstanden ist.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitorAprs {
    /// Schlüssel der Station bzw. des Objekts.
    pub key: String,
    /// Zeit (Unix-ms) des Spurpunkts.
    pub ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitorEntry {
    /// Wanduhrzeit in ms seit 1970 (UTC).
    pub time_ms: u64,
    pub port: PortId,
    pub dir: Dir,
    pub summary: Option<FrameSummary>,
    /// Info-Feld als Text (`text::decode_rx`) bzw. die Debug-Meldung.
    pub text: String,
    /// Frame-Bytes ohne FCS (bei Debug ggf. die verworfenen Rohdaten).
    pub raw: Vec<u8>,
    /// Gepackter hamterm-Chat (CHAT/1): entpackter Klartext unter den
    /// tatsächlich gesendeten Bytes (`text`). Kompression ist keine
    /// Verschlüsselung; der Monitor zeigt beides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plain: Option<String>,
    /// Gepackter Chat, Klartext (noch) nicht lesbar: Verlauf fehlt bis zum
    /// nächsten Neuvorladen (Einstieg mitten in der Verbindung).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub plain_missing: bool,
    /// Nur bei empfangenen Frames, die eine APRS-Position (neuen Spurpunkt)
    /// ergeben haben.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aprs: Option<MonitorAprs>,
}

impl MonitorEntry {
    pub fn frame(time_ms: u64, port: PortId, dir: Dir, frame: &Frame, raw: Vec<u8>) -> Self {
        MonitorEntry {
            time_ms,
            port,
            dir,
            summary: Some(frame.summary()),
            text: info_text(frame),
            raw,
            plain: None,
            plain_missing: false,
            aprs: None,
        }
    }

    pub fn debug(time_ms: u64, port: PortId, text: impl Into<String>, raw: Vec<u8>) -> Self {
        MonitorEntry {
            time_ms,
            port,
            dir: Dir::Debug,
            summary: None,
            text: text.into(),
            raw,
            plain: None,
            plain_missing: false,
            aprs: None,
        }
    }
}

/// Info-Feld für die Anzeige: beginnt es in einem I-/UI-Frame mit einem
/// hamterm-Block, steht dessen Beschreibung samt den Nutzdaten da, so wie
/// sie über die Luft gehen (gepackt, signiert bzw. Dateidaten unverändert).
fn info_text(frame: &Frame) -> String {
    if matches!(frame.control, Control::I { .. } | Control::UI { .. })
        && frame.info.starts_with(&hframe::MARKER)
    {
        if let (Some(desc), Some(b)) = (
            hframe::describe(&frame.info),
            hframe::first_block(&frame.info),
        ) {
            if b.payload.is_empty() {
                return desc;
            }
            return format!("{desc}: {}", text::decode_rx(&b.payload));
        }
    }
    text::decode_rx(&frame.info)
}

/// Aktuelle Wanduhrzeit in ms seit 1970.
pub fn wall_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hmode::frame::{encode, Block, CH_CHAT};
    use hamterm_ax25::{Address, Callsign};

    fn frame(control: Control, info: Vec<u8>) -> Frame {
        Frame {
            addr: Address {
                dest: Callsign::parse("OE5DXL").unwrap(),
                src: Callsign::parse("OE2WAO").unwrap(),
                digis: Vec::new(),
                command: true,
            },
            control,
            pid: Some(0xF0),
            info,
        }
    }

    #[test]
    fn monitor_shows_decoded_block() {
        let info = encode(&Block {
            channel: CH_CHAT,
            kind: 0,
            payload: b"73".to_vec(),
        })
        .unwrap();
        let f = frame(
            Control::I {
                ns: 0,
                nr: 0,
                p: false,
            },
            info.clone(),
        );
        let e = MonitorEntry::frame(0, PortId(1), Dir::Rx, &f, f.encode());
        assert!(e.text.contains("hamterm CHAT/0 2 B"), "{}", e.text);
        assert!(e.text.contains("73"), "{}", e.text);
        assert_eq!(e.raw, f.encode(), "Hex bleibt");
        // Auch UI; kein Block in einem anderen Frame-Typ.
        let u = frame(Control::UI { pf: false }, info.clone());
        assert!(MonitorEntry::frame(0, PortId(1), Dir::Rx, &u, vec![])
            .text
            .contains("hamterm CHAT"));
        let t = frame(Control::TEST { pf: false }, info);
        assert!(!MonitorEntry::frame(0, PortId(1), Dir::Rx, &t, vec![])
            .text
            .contains("hamterm CHAT"));
        // Kaputter Block bleibt Text.
        let bad = frame(
            Control::UI { pf: false },
            vec![0x1A, 0x68, 0x10, 1, b'x', 0, 0],
        );
        assert!(!MonitorEntry::frame(0, PortId(1), Dir::Rx, &bad, vec![])
            .text
            .contains("hamterm"));
    }
}
