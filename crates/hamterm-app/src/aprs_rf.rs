//! Funkwege einer APRS-Station aus den gespeicherten Frames: Wer hat welche
//! Position gehört? (Linien wie „Show Rf“ in aprsmap, `rftracks` in aprsmap.mod.)

use std::collections::HashMap;

use hamterm_aprs::parse::{Body, Packet};
use hamterm_aprs::stations::{heard_by, NET_PORT, OBJECT_KEY_PREFIX};
use hamterm_aprs::types::PosReport;
use hamterm_aprs::{Position, Symbol};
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
    /// Gateway desselben Rufzeichens, falls `gate` seinen Standort nicht
    /// sendet (nur bei Objekten); in Großbuchstaben wie die meisten Stationen.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub near: Option<String>,
    /// Zahl der Baken auf diesem Weg.
    pub count: u32,
    pub last_ms: i64,
}

/// Funkwege der Station `key`, gleiche Wege zusammengefasst, in der
/// Reihenfolge des ersten Empfangs. Für Objekte und Items leer: gehört wird
/// deren Absender, nicht das Objekt an seiner Position. Ausnahme ist, was
/// sich bewegt (`moving`): Ballone, Schiffe, Flugzeuge senden selbst kein
/// APRS, eine Station meldet sie. Der Weg führt dann zu deren Absender.
pub fn heard_paths(rows: &[AprsFrameRow], key: &str) -> Vec<HeardPath> {
    let object = key.strip_prefix(OBJECT_KEY_PREFIX);
    let mut moves = false;
    let mut out: Vec<HeardPath> = Vec::new();
    let mut index = HashMap::new();
    for row in rows {
        let Some(pkt) = decode_aprs_row(row) else {
            continue;
        };
        let net = row.port == NET_PORT;
        let (pos, digis, gate, near) = if let Some(name) = object {
            let Some(report) = object_report(&pkt, name) else {
                continue;
            };
            moves |= moving(report);
            let pos = report.pos;
            let near = net.then(|| gate_of_same_call(&pkt)).flatten();
            (pos, Vec::new(), Some(pkt.src.clone()), near)
        } else {
            if pkt.src != key {
                continue;
            }
            let pos = match &pkt.body {
                Body::Position(r) | Body::Weather { pos: Some(r), .. } => r.pos,
                _ => continue,
            };
            let Some((digis, gate)) = heard_by(&pkt, net) else {
                continue;
            };
            (pos, digis, gate, None)
        };
        let id = (
            pos.lat.to_bits(),
            pos.lon.to_bits(),
            digis.clone(),
            gate.clone(),
            near.clone(),
        );
        let i = *index.entry(id).or_insert_with(|| {
            out.push(HeardPath {
                pos,
                digis,
                gate,
                near,
                count: 0,
                last_ms: 0,
            });
            out.len() - 1
        });
        out[i].count += 1;
        out[i].last_ms = row.ts_ms;
    }
    if object.is_some() && !moves {
        return Vec::new();
    }
    out
}

const BALLOON: Symbol = Symbol {
    table: '/',
    code: 'O',
};

/// Ballon (auch gelandet) oder Objekt mit Geschwindigkeit. Eine geänderte
/// Position allein zählt nicht (Aktivitäten, korrigierte Standorte); beim
/// Wettersymbol steht an derselben Stelle der Wind.
fn moving(r: &PosReport) -> bool {
    r.symbol == BALLOON || (r.symbol.code != '_' && r.speed_kmh.is_some_and(|v| v > 0.0))
}

/// Bericht des Objekts oder Items `name`, wenn `pkt` es meldet (nicht löscht).
fn object_report<'a>(pkt: &'a Packet, name: &str) -> Option<&'a PosReport> {
    match &pkt.body {
        Body::Object {
            name: n,
            alive: true,
            report,
            ..
        }
        | Body::Item {
            name: n,
            alive: true,
            report,
            ..
        } if n == name => Some(report),
        _ => None,
    }
}

/// Gateway hinter dem q-Konstrukt, wenn es dem Absender gehört (andere SSID).
fn gate_of_same_call(pkt: &Packet) -> Option<String> {
    let base = |c: &str| c.split('-').next().unwrap_or(c).to_ascii_uppercase();
    let q = pkt.path.iter().position(|h| h.call.starts_with("qA"))?;
    let gate = &pkt.path.get(q + 1)?.call;
    (*gate != pkt.src && base(gate) == base(&pkt.src)).then(|| gate.to_ascii_uppercase())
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

    #[test]
    fn balloon_heard_by_senders_of_its_object() {
        let bal = "S123     *131100h4748.10N/01302.69EO073/020/A=068058";
        let rows = vec![
            net(1, &format!("OE2ABC-12>APRS,qAO,OE2ABC-10:;{bal}")),
            net(2, &format!("OE2ABC-12>APRS,qAO,OE2ABC-10:;{bal}")),
            // Gateway eines anderen Rufzeichens sagt nichts über den Standort.
            net(3, &format!("OE5XYZ-11>APRS,qAO,OE2ABC-10:;{bal}")),
            // Über TCPIP eingespeist: gehört hat der Absender trotzdem.
            net(4, &format!("OE5DEF>APRS,TCPIP*,qAC,T2TEST:;{bal}")),
            // Anderer Ballon, gelöschtes Objekt.
            net(
                5,
                "OE5XYZ-11>APRS,qAO,OE2ABC-10:;S999     *131100h4748.10N/01302.69EO",
            ),
            net(
                6,
                "OE5XYZ-11>APRS,qAO,OE2ABC-10:;S123     _131100h4748.10N/01302.69EO",
            ),
        ];
        let h = heard_paths(&rows, "obj:S123");
        let got: Vec<_> = h
            .iter()
            .map(|p| (p.gate.as_deref(), p.near.as_deref(), p.count))
            .collect();
        assert_eq!(
            got,
            [
                (Some("OE2ABC-12"), Some("OE2ABC-10"), 2),
                (Some("OE5XYZ-11"), None, 1),
                (Some("OE5DEF"), None, 1),
            ]
        );
        assert!(h.iter().all(|p| p.digis.is_empty()));
        // Andere Objekte (hier ein Relais) hört niemand an ihrer Position.
        let relay = [net(
            1,
            "OE2ABC>APRS,qAR,OE2XZR-10:;RELAIS   *131100h4748.10N/01302.69Er",
        )];
        assert!(heard_paths(&relay, "obj:RELAIS").is_empty());
    }

    #[test]
    fn moving_objects_lead_to_their_sender() {
        let obj = |sender: &str, name: &str, data: &str| {
            format!("{sender}>APRS,TCPIP*,qAS,oe2abc:;{name:<9}*131100z{data}")
        };
        let rows = vec![
            net(1, &obj("OE2ABC-15", "SCHIFF", "4748.10N/01302.69Es122/000")),
            net(
                2,
                &obj("OE2ABC-15", "SCHIFF", "4748.20N/01302.69Es122/012MS TEST"),
            ),
            // Ohne Geschwindigkeit, nur verschoben.
            net(3, &obj("OE2ABC-15", "GIPFEL", "4748.10N/01302.69E.")),
            net(4, &obj("OE2ABC-15", "GIPFEL", "4748.90N/01302.69E.")),
            // Wetterobjekt: Windrichtung und Windgeschwindigkeit.
            net(
                5,
                &obj("OE2ABC-15", "WETTER", "4748.10N/01302.69E_230/012g004t029"),
            ),
        ];
        let h = heard_paths(&rows, "obj:SCHIFF");
        assert_eq!(h.len(), 2, "auch die Position im Stillstand");
        assert_eq!(h[0].gate.as_deref(), Some("OE2ABC-15"));
        assert_eq!(h[0].near.as_deref(), Some("OE2ABC"));
        assert!(heard_paths(&rows, "obj:GIPFEL").is_empty());
        assert!(heard_paths(&rows, "obj:WETTER").is_empty());
    }
}
