//! Funkwege einer APRS-Station aus den gespeicherten Frames: Wer hat welche
//! Position gehört? (Linien wie „Show Rf“ in aprsmap, `rftracks` in aprsmap.mod.)

use std::collections::HashMap;

use hamterm_aprs::parse::Body;
use hamterm_aprs::stations::{heard_by, NET_PORT, OBJECT_KEY_PREFIX};
use hamterm_aprs::Position;
use serde::Serialize;

use crate::engine::decode_aprs_row;
use crate::store::aprs::AprsFrameRow;

/// Ein Funkweg: gemeldete Position, namentlich bekannte Digis in Reihenfolge
/// und der Igate; `gate` = `None` heißt an der eigenen Station gehört.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct HeardPath {
    pub pos: Position,
    pub digis: Vec<String>,
    pub gate: Option<String>,
    /// Zahl der Baken auf diesem Weg.
    pub count: u32,
    pub last_ms: i64,
}

/// Funkwege der Station `key`, gleiche Wege zusammengefasst, in der
/// Reihenfolge des ersten Empfangs. Für Objekte und Items leer: gehört wird
/// deren Absender, nicht das Objekt an seiner Position.
pub fn heard_paths(rows: &[AprsFrameRow], key: &str) -> Vec<HeardPath> {
    if key.starts_with(OBJECT_KEY_PREFIX) {
        return Vec::new();
    }
    let mut out: Vec<HeardPath> = Vec::new();
    let mut index = HashMap::new();
    for row in rows {
        let Some(pkt) = decode_aprs_row(row) else {
            continue;
        };
        if pkt.src != key {
            continue;
        }
        let pos = match &pkt.body {
            Body::Position(r) | Body::Weather { pos: Some(r), .. } => r.pos,
            _ => continue,
        };
        let Some((digis, gate)) = heard_by(&pkt, row.port == NET_PORT) else {
            continue;
        };
        let id = (
            pos.lat.to_bits(),
            pos.lon.to_bits(),
            digis.clone(),
            gate.clone(),
        );
        let i = *index.entry(id).or_insert_with(|| {
            out.push(HeardPath {
                pos,
                digis,
                gate,
                count: 0,
                last_ms: 0,
            });
            out.len() - 1
        });
        out[i].count += 1;
        out[i].last_ms = row.ts_ms;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net(ts: i64, line: &str) -> AprsFrameRow {
        AprsFrameRow {
            ts_ms: ts,
            port: NET_PORT,
            raw: line.as_bytes().to_vec(),
        }
    }

    #[test]
    fn groups_by_position_and_way() {
        let rows = vec![
            net(1, "OE2XYZ-9>APRS,qAR,OE2XZR-10:!4748.10N/01302.69E>"),
            net(2, "OE2XYZ-9>APRS,qAR,OE2XZR-10:!4748.10N/01302.69E>"),
            net(
                3,
                "OE2XYZ-9>APRS,OE5XDO-2*,WIDE2-1,qAO,OE5XBR:!4749.10N/01302.69E>",
            ),
            net(4, "OE2XYZ-9>APRS,TCPIP*,qAC,T2FFL:!4750.10N/01302.69E>"),
            net(5, "OE2ABC>APRS,qAR,OE2XZR-10:!4748.10N/01302.69E>OE2XYZ-9"),
            net(6, "OE2XYZ-9>APRS,qAR,OE2XZR-10:>Status"),
        ];
        let h = heard_paths(&rows, "OE2XYZ-9");
        assert_eq!(h.len(), 2);
        assert_eq!((h[0].count, h[0].last_ms), (2, 2));
        assert_eq!(h[0].gate.as_deref(), Some("OE2XZR-10"));
        assert_eq!(h[1].digis, ["OE5XDO-2"]);
        assert_eq!(h[1].gate.as_deref(), Some("OE5XBR"));
        assert!(heard_paths(&rows, "obj:OE2XYZ-9").is_empty());
    }
}
