//! Wetterverlauf einer APRS-Station aus den gespeicherten Frames (Grafiken
//! beim Anklicken einer Wetterstation, wie `wxgraph` in aprsmap).

use hamterm_aprs::parse::Body;
use hamterm_aprs::stations::OBJECT_KEY_PREFIX;
use serde::Serialize;

use crate::engine::decode_aprs_row;
use crate::store::aprs::AprsFrameRow;

/// Zeitraum des Verlaufs (ms).
pub const WX_HISTORY_MS: i64 = 24 * 3_600_000;

/// Ein Wetterbericht mit Empfangszeit; `weather` aufbereitet wie `Station::weather`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WxSample {
    pub ts_ms: i64,
    pub weather: String,
}

/// Wetterberichte der Station `key` (Rufzeichen oder `obj:<Name>`) aus `rows`,
/// in der Reihenfolge der Zeilen.
pub fn wx_history(rows: &[AprsFrameRow], key: &str) -> Vec<WxSample> {
    let object = key.strip_prefix(OBJECT_KEY_PREFIX);
    let needle = object.unwrap_or(key).as_bytes();
    let mut out = Vec::new();
    for row in rows {
        // NET-Zeilen sind Text: ohne den Namen darin gar nicht erst zerlegen.
        if row.port == hamterm_aprs::stations::NET_PORT
            && !needle.is_empty()
            && !row.raw.windows(needle.len()).any(|w| w == needle)
        {
            continue;
        }
        let Some(pkt) = decode_aprs_row(row) else {
            continue;
        };
        let weather = match (&pkt.body, object) {
            (Body::Weather { raw, .. }, None) if pkt.src == key => raw,
            (
                Body::Object {
                    name,
                    weather: Some(w),
                    ..
                }
                | Body::Item {
                    name,
                    weather: Some(w),
                    ..
                },
                Some(o),
            ) if name == o => w,
            _ => continue,
        };
        out.push(WxSample {
            ts_ms: row.ts_ms,
            weather: weather.clone(),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use hamterm_aprs::stations::NET_PORT;

    fn net(ts: i64, line: &str) -> AprsFrameRow {
        AprsFrameRow {
            ts_ms: ts,
            port: NET_PORT,
            raw: line.as_bytes().to_vec(),
        }
    }

    #[test]
    fn station_and_object_history() {
        let rows = vec![
            net(1, "OE2XYZ-13>APRS,TCPIP*:!4748.10N/01302.69E_090/005t041"),
            net(2, "OE2XYZ-13>APRS,TCPIP*:>Status"),
            net(3, "OE2ABC>APRS,TCPIP*:!4748.10N/01302.69E_090/005t050"),
            net(
                4,
                "OE2WAO-15>APRS,TCPIP*:;OE-11049 *210650z4805.83N/01309.07E_159/004g008t033",
            ),
            net(
                5,
                "OE2XYZ-13>APRS,TCPIP*:@092345z4748.10N/01302.69E_090/005t039",
            ),
        ];
        let h = wx_history(&rows, "OE2XYZ-13");
        assert_eq!(h.iter().map(|s| s.ts_ms).collect::<Vec<_>>(), vec![1, 5]);
        assert!(h[1].weather.contains("t039"));
        let o = wx_history(&rows, "obj:OE-11049");
        assert_eq!(o.len(), 1);
        assert!(o[0].weather.starts_with("/210650z"));
        assert!(wx_history(&rows, "OE2NIX").is_empty());
    }
}
