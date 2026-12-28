//! Zerlegen eines APRS-Pakets (Kopf und Infofeld) in typisierte Inhalte.
//!
//! Nachbau des Verfahrens aus aprsmap/aprsdecode (dxlAPRS, Christian Rabler OE5DXL),
//! GPL-2.0-or-later.

use crate::emergency::{self, Emergency};
use crate::message::{parse_message, Message};
use crate::mice::{self, MiceMsg};
use crate::position::{apply_dao, course_speed_alt, parse_compressed, parse_uncompressed};
use crate::types::PosReport;
use serde::{Deserialize, Serialize};

/// Ein Digipeater im Pfad; `repeated` entspricht dem `*`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathHop {
    pub call: String,
    pub repeated: bool,
}

/// Ein zerlegtes APRS-Paket.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Packet {
    pub src: String,
    pub dest: String,
    pub path: Vec<PathHop>,
    pub third_party: bool,
    pub body: Body,
    pub raw: String,
    /// Notfallkennzeichen (Mic-E-Status, Symbol, Kennung).
    #[serde(default)]
    pub emergency: Option<Emergency>,
}

/// Inhalt eines Pakets.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Body {
    Position(PosReport),
    Object {
        name: String,
        alive: bool,
        report: PosReport,
        /// Wetterbericht des Objekts (Symbol `_`), aufbereitet wie bei `Weather::raw`.
        #[serde(default)]
        weather: Option<String>,
    },
    Item {
        name: String,
        alive: bool,
        report: PosReport,
        /// Wetterbericht des Items (Symbol `_`), aufbereitet wie bei `Weather::raw`.
        #[serde(default)]
        weather: Option<String>,
    },
    Status {
        text: String,
    },
    Message(Message),
    Weather {
        raw: String,
        pos: Option<PosReport>,
    },
    Other {
        raw: String,
    },
}

/// Paket im TNC2-Format `SRC>DEST,HOP*,HOP:info` (Nicht-ASCII und Steuerzeichen als `<0xNN>`).
pub fn tnc2(src: &str, dest: &str, path: &[PathHop], info: &[u8]) -> String {
    let mut s = format!("{src}>{dest}");
    for h in path {
        s.push(',');
        s.push_str(&h.call);
        if h.repeated {
            s.push('*');
        }
    }
    s.push(':');
    for &b in info {
        if (0x20..0x7f).contains(&b) {
            s.push(char::from(b));
        } else {
            s.push_str(&format!("<0x{b:02X}>"));
        }
    }
    s
}

/// Pfadglieder aus einer kommagetrennten Liste.
fn parse_hops(list: &str) -> Vec<PathHop> {
    list.split(',')
        .filter(|h| !h.is_empty())
        .map(|h| match h.strip_suffix('*') {
            Some(c) => PathHop {
                call: c.to_string(),
                repeated: true,
            },
            None => PathHop {
                call: h.to_string(),
                repeated: false,
            },
        })
        .collect()
}

/// TNC2-Zeile `SRC>DEST,PFAD:info` (z. B. von APRS-IS) zerlegen: (Absender,
/// Ziel, Pfad, Info). `None` ohne `>` oder `:` oder bei leerem Absender.
/// q-Konstrukte und Serverrufzeichen bleiben im Pfad.
pub fn parse_tnc2_line(line: &[u8]) -> Option<(String, String, Vec<PathHop>, Vec<u8>)> {
    let colon = line.iter().position(|&b| b == b':')?;
    let head = String::from_utf8_lossy(&line[..colon]).into_owned();
    let (src, tail) = head.split_once('>')?;
    if src.is_empty() {
        return None;
    }
    let mut parts = tail.splitn(2, ',');
    let dest = parts.next().unwrap_or("");
    let path = parse_hops(parts.next().unwrap_or(""));
    Some((
        src.to_string(),
        dest.to_string(),
        path,
        line[colon + 1..].to_vec(),
    ))
}

/// Fremdpaket `}SRC>DEST,PFAD:info` auspacken.
fn unwrap_third_party(info: &[u8]) -> Option<(String, String, Vec<PathHop>, &[u8])> {
    let rest = info.get(1..)?;
    let colon = rest.iter().position(|&b| b == b':')?;
    let head = String::from_utf8_lossy(&rest[..colon]).into_owned();
    let (src, tail) = head.split_once('>')?;
    let mut parts = tail.splitn(2, ',');
    let dest = parts.next().unwrap_or("");
    let path = parse_hops(parts.next().unwrap_or(""));
    let valid = |c: &str| {
        let c = c.strip_suffix('*').unwrap_or(c);
        (1..=9).contains(&c.len()) && c.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    if !valid(src) || !valid(dest) || !path.iter().all(|h| valid(&h.call)) {
        return None;
    }
    Some((src.to_string(), dest.to_string(), path, &rest[colon + 1..]))
}

/// Positionsdaten (unkomprimiert oder komprimiert) samt Kommentar.
fn parse_pos_data(data: &[u8]) -> Option<PosReport> {
    let (pos, symbol, course, speed, alt, used) = if data.first()?.is_ascii_digit() {
        let (p, s, n) = parse_uncompressed(data)?;
        (p, s, None, None, None, n)
    } else {
        parse_compressed(data)?
    };
    let mut comment = String::from_utf8_lossy(data.get(used..)?).into_owned();
    let pos = apply_dao(pos, &mut comment);
    let (c2, s2, a2) = course_speed_alt(&mut comment);
    Some(PosReport {
        pos,
        symbol,
        course: course.or(c2),
        speed_kmh: speed.or(s2),
        altitude_m: alt.or(a2),
        comment,
        messaging: false,
        timestamp: None,
    })
}

/// Bericht mit Zeitstempel (7 Zeichen) vor den Positionsdaten.
fn parse_with_timestamp(data: &[u8]) -> Option<PosReport> {
    let ts = String::from_utf8_lossy(data.get(..7)?).into_owned();
    let mut r = parse_pos_data(data.get(7..)?)?;
    r.timestamp = Some(ts);
    Some(r)
}

/// Mic-E-Status, wenn das Paket ein gültiges Mic-E-Paket ist.
fn mice_status(dest: &str, info: &[u8]) -> Option<MiceMsg> {
    mice::parse(dest, info).map(|(_, m)| m)
}

fn typed_body(dest: &str, info: &[u8]) -> Option<Body> {
    let rest = info.get(1..)?;
    match *info.first()? {
        b'!' | b'=' => {
            let mut r = parse_pos_data(rest)?;
            r.messaging = info[0] == b'=';
            Some(position_or_weather(r, info))
        }
        b'/' | b'@' => {
            let mut r = parse_with_timestamp(rest)?;
            r.messaging = info[0] == b'@';
            Some(position_or_weather(r, info))
        }
        b'`' | b'\'' | 0x1c | 0x1d => {
            let (r, _msg) = mice::parse(dest, info)?;
            Some(Body::Position(r))
        }
        b';' => {
            let name = String::from_utf8_lossy(rest.get(..9)?)
                .trim_end_matches(' ')
                .to_string();
            let alive = match *rest.get(9)? {
                b'*' => true,
                b'_' => false,
                _ => return None,
            };
            let data = rest.get(10..)?;
            let report = parse_with_timestamp(data)?;
            // Wie ein Bericht `/` mit Zeitstempel, damit die Wetterauswertung gleich bleibt.
            let weather =
                (report.symbol.code == '_').then(|| format!("/{}", String::from_utf8_lossy(data)));
            Some(Body::Object {
                name,
                alive,
                report,
                weather,
            })
        }
        b')' => {
            let end = rest
                .iter()
                .take(10)
                .position(|&b| b == b'!' || b == b'_')
                .filter(|&e| e >= 3)?;
            let name = String::from_utf8_lossy(&rest[..end]).into_owned();
            let alive = rest[end] == b'!';
            let data = rest.get(end + 1..)?;
            let report = parse_pos_data(data)?;
            // Wie ein Bericht `!` ohne Zeitstempel.
            let weather =
                (report.symbol.code == '_').then(|| format!("!{}", String::from_utf8_lossy(data)));
            Some(Body::Item {
                name,
                alive,
                report,
                weather,
            })
        }
        b'>' => Some(Body::Status {
            text: String::from_utf8_lossy(rest).into_owned(),
        }),
        b':' => Some(Body::Message(parse_message(info)?)),
        b'_' => Some(Body::Weather {
            raw: String::from_utf8_lossy(info).into_owned(),
            pos: None,
        }),
        _ => None,
    }
}

/// Position mit Wettersymbol `_` ist ein Wetterbericht.
fn position_or_weather(r: PosReport, info: &[u8]) -> Body {
    if r.symbol.code == '_' {
        Body::Weather {
            raw: String::from_utf8_lossy(info).into_owned(),
            pos: Some(r),
        }
    } else {
        Body::Position(r)
    }
}

/// Paket zerlegen; schlägt die Typisierung fehl, bleibt `Body::Other`.
pub fn parse(src: &str, dest: &str, path: &[PathHop], info: &[u8]) -> Packet {
    let mut src = src.to_string();
    let mut dest = dest.to_string();
    let mut path = path.to_vec();
    let mut info = info;
    let mut third_party = false;
    while info.first() == Some(&b'}') {
        match unwrap_third_party(info) {
            Some((s, d, p, i)) => {
                src = s;
                dest = d;
                path = p;
                info = i;
                third_party = true;
            }
            None => break,
        }
    }
    let body = typed_body(&dest, info).unwrap_or_else(|| Body::Other {
        raw: String::from_utf8_lossy(info).into_owned(),
    });
    let raw = tnc2(&src, &dest, &path, info);
    let emergency = emergency::detect(&body, mice_status(&dest, info));
    Packet {
        src,
        dest,
        path,
        third_party,
        body,
        raw,
        emergency,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::MessageKind;

    fn hop(c: &str, r: bool) -> PathHop {
        PathHop {
            call: c.into(),
            repeated: r,
        }
    }

    #[test]
    fn tnc2_line_with_q_construct() {
        let (src, dest, path, info) =
            parse_tnc2_line(b"OE5XYZ-9>APRS,WIDE2-1,qAR,OE2XZR-10:!4748.21N/01302.59E>Test")
                .unwrap();
        assert_eq!(src, "OE5XYZ-9");
        assert_eq!(dest, "APRS");
        let calls: Vec<&str> = path.iter().map(|h| h.call.as_str()).collect();
        assert_eq!(calls, ["WIDE2-1", "qAR", "OE2XZR-10"]);
        assert!(info.starts_with(b"!4748"));
    }

    #[test]
    fn tnc2_line_rejects_garbage() {
        assert!(parse_tnc2_line(b"# aprsc 2.1").is_none());
        assert!(parse_tnc2_line(b"NOCOLON>APRS").is_none());
        assert!(parse_tnc2_line(b">APRS:x").is_none());
    }

    fn p(info: &[u8]) -> Packet {
        parse("OE2WAO", "APRS", &[], info)
    }

    #[test]
    fn position_with_messaging() {
        match p(b"=4748.21N/01306.58E#Gaisberg").body {
            Body::Position(r) => {
                assert!(r.messaging);
                assert_eq!(r.comment, "Gaisberg");
            }
            b => panic!("{b:?}"),
        }
    }

    #[test]
    fn position_with_timestamp() {
        match p(b"@092345z4903.50N/07201.75W>").body {
            Body::Position(r) => assert_eq!(r.timestamp.as_deref(), Some("092345z")),
            b => panic!("{b:?}"),
        }
    }

    #[test]
    fn object_alive_and_killed() {
        match p(b";LEADER   *092345z4903.50N/07201.75W>").body {
            Body::Object { name, alive, .. } => {
                assert_eq!(name, "LEADER");
                assert!(alive);
            }
            b => panic!("{b:?}"),
        }
        match p(b";LEADER   _092345z4903.50N/07201.75W>").body {
            Body::Object { alive, .. } => assert!(!alive),
            b => panic!("{b:?}"),
        }
    }

    #[test]
    fn object_and_item_with_weather() {
        let o = p(b";OE-11049 *210650z4805.83N/01309.07E_159/004g008t033r000p027P000h00b10090L000 Mattighofen");
        match o.body {
            Body::Object { name, weather, .. } => {
                assert_eq!(name, "OE-11049");
                assert_eq!(
                    weather.as_deref(),
                    Some("/210650z4805.83N/01309.07E_159/004g008t033r000p027P000h00b10090L000 Mattighofen")
                );
            }
            b => panic!("{b:?}"),
        }
        match p(b")WX1!4903.50N/07201.75W_090/005t041").body {
            Body::Item { weather, .. } => {
                assert_eq!(weather.as_deref(), Some("!4903.50N/07201.75W_090/005t041"))
            }
            b => panic!("{b:?}"),
        }
        match p(b";LEADER   *092345z4903.50N/07201.75W>").body {
            Body::Object { weather, .. } => assert!(weather.is_none()),
            b => panic!("{b:?}"),
        }
    }

    #[test]
    fn item() {
        match p(b")AID #2!4903.50N/07201.75WA").body {
            Body::Item { name, alive, .. } => {
                assert_eq!(name, "AID #2");
                assert!(alive);
            }
            b => panic!("{b:?}"),
        }
    }

    #[test]
    fn message_with_number_and_reply_ack() {
        match p(b":OE2WAO-9 :Hallo{AB}CD").body {
            Body::Message(m) => {
                assert_eq!(m.addressee, "OE2WAO-9");
                assert_eq!(
                    m.kind,
                    MessageKind::Text {
                        text: "Hallo".into(),
                        number: Some("AB".into()),
                        reply_ack: Some("CD".into())
                    }
                );
            }
            b => panic!("{b:?}"),
        }
    }

    #[test]
    fn ack_and_rej() {
        match p(b":OE2WAO   :ack12").body {
            Body::Message(m) => assert_eq!(
                m.kind,
                MessageKind::Ack {
                    number: "12".into(),
                    reply_ack: None
                }
            ),
            b => panic!("{b:?}"),
        }
        match p(b":OE2WAO   :rej12").body {
            Body::Message(m) => assert_eq!(
                m.kind,
                MessageKind::Rej {
                    number: "12".into()
                }
            ),
            b => panic!("{b:?}"),
        }
    }

    /// Reply-Ack-Format (APRS 1.1): aprsmap u. a. quittieren `{WB}` mit `ackWB}`.
    #[test]
    fn ack_rej_reply_ack_format() {
        let kind = |i: &[u8]| match p(i).body {
            Body::Message(m) => m.kind,
            b => panic!("{b:?}"),
        };
        let ack = |n: &str, r: Option<&str>| MessageKind::Ack {
            number: n.into(),
            reply_ack: r.map(Into::into),
        };
        assert_eq!(kind(b":OE2WAO   :ackWB}"), ack("WB", None));
        assert_eq!(kind(b":OE2WAO   :ackWB}CD"), ack("WB", Some("CD")));
        assert_eq!(kind(b":OE2WAO   :ack12 \r"), ack("12", None));
        assert_eq!(
            kind(b":OE2WAO   :rejWB}"),
            MessageKind::Rej {
                number: "WB".into()
            }
        );
        assert!(matches!(kind(b":OE2WAO   :ack}"), MessageKind::Text { .. }));
        assert!(matches!(
            kind(b":OE2WAO   :ack123456}"),
            MessageKind::Text { .. }
        ));
    }

    #[test]
    fn bulletin() {
        match p(b":BLN1     :Treffen Sa").body {
            Body::Message(m) => assert_eq!(
                m.kind,
                MessageKind::Bulletin {
                    id: "1".into(),
                    text: "Treffen Sa".into()
                }
            ),
            b => panic!("{b:?}"),
        }
    }

    #[test]
    fn bulletin_without_reference_number_and_nws() {
        let kind = |info: &[u8]| match p(info).body {
            Body::Message(m) => m.kind,
            b => panic!("{b:?}"),
        };
        let bulletin = |info: &[u8]| match kind(info) {
            MessageKind::Bulletin { id, text } => (id, text),
            k => panic!("{k:?}"),
        };
        // Die Nummer am Ende dient nur als Verweis, Bulletins bestätigt niemand.
        assert_eq!(
            bulletin(b":BLN0     :digi {001"),
            ("0".into(), "digi ".into())
        );
        assert_eq!(
            bulletin(b":NWS-WARN :092010z,THUNDER_STORM,AR_ASHLEY,{S9JbA"),
            ("NWS-WARN".into(), "092010z,THUNDER_STORM,AR_ASHLEY,".into())
        );
        // Ein Rufzeichen, das nur ähnlich beginnt, ist keine Warnung.
        assert!(matches!(
            kind(b":NW5ABC   :Hallo"),
            MessageKind::Text { .. }
        ));
    }

    #[test]
    fn third_party_unwrapped() {
        let k = p(b"}OE5XYZ>APRS,TCPIP,OE2XZR-10*:!4748.21N/01306.58E-");
        assert_eq!(k.src, "OE5XYZ");
        assert!(k.third_party);
        assert_eq!(k.path.len(), 2);
        assert!(k.path[1].repeated);
        assert!(matches!(k.body, Body::Position(_)));
    }

    #[test]
    fn status_and_other() {
        assert!(matches!(p(b">Bin unterwegs").body, Body::Status { .. }));
        assert!(matches!(p(b"T#005,1,2,3").body, Body::Other { .. }));
    }

    #[test]
    fn weather_position() {
        match p(b"!4748.21N/01306.58E_090/005g010t050").body {
            Body::Weather { pos, .. } => assert!(pos.is_some()),
            b => panic!("{b:?}"),
        }
        assert!(matches!(
            p(b"_10090556c220s004g005t077").body,
            Body::Weather { pos: None, .. }
        ));
    }

    #[test]
    fn parse_never_panics_on_truncations() {
        let infos: [&[u8]; 14] = [
            b"=4748.21N/01306.58E#Gaisberg",
            b"@092345z4903.50N/07201.75W>",
            b";LEADER   *092345z4903.50N/07201.75W>",
            b";LEADER   _092345z4903.50N/07201.75W>",
            b")AID #2!4903.50N/07201.75WA",
            b":OE2WAO-9 :Hallo{AB}CD",
            b":OE2WAO   :ack12",
            b":OE2WAO   :rej12",
            b":BLN1     :Treffen Sa",
            b"}OE5XYZ>APRS,TCPIP,OE2XZR-10*:!4748.21N/01306.58E-",
            b">Bin unterwegs",
            b"T#005,1,2,3",
            b"!4748.21N/01306.58E_090/005g010t050",
            b"`c5Il!l>/]\"4}=",
        ];
        for info in infos {
            for n in 0..=info.len() {
                parse("A", "APRS", &[], &info[..n]);
                parse("A", "T4SVQP", &[], &info[..n]);
            }
            for i in 0..info.len() {
                let mut v = info.to_vec();
                v[i] = 0xFF;
                parse("A", "APRS", &[], &v);
                parse("A", "T4SVQP", &[], &v);
            }
        }
        parse("A", "B", &[], &[b'}'; 1000]);
    }

    #[test]
    fn tnc2_format() {
        assert_eq!(
            tnc2("OE2WAO", "APHMTM", &[hop("WIDE2-1", true)], b"=x"),
            "OE2WAO>APHMTM,WIDE2-1*:=x"
        );
        assert_eq!(tnc2("A", "B", &[], &[0xE4]), "A>B:<0xE4>");
        assert_eq!(tnc2("A", "B", &[], b"a\x1b[2Jb\r"), "A>B:a<0x1B>[2Jb<0x0D>");
    }

    #[test]
    fn ack_rej_strict_and_numbers() {
        let kind = |i: &[u8]| match p(i).body {
            Body::Message(m) => m.kind,
            b => panic!("{b:?}"),
        };
        assert!(matches!(
            kind(b":OE2WAO   :acknowledged"),
            MessageKind::Text { .. }
        ));
        assert!(matches!(kind(b":OE2WAO   :ack"), MessageKind::Text { .. }));
        assert!(matches!(kind(b":OE2WAO   :ack12"), MessageKind::Ack { .. }));
        assert!(matches!(
            kind(b":OE2WAO   :ack123456"),
            MessageKind::Text { .. }
        ));
        match kind(b":OE2WAO   :Hi{123456") {
            MessageKind::Text { number, .. } => assert_eq!(number, None),
            k => panic!("{k:?}"),
        }
        match kind(b":OE2WAO   :Hi{AB}") {
            MessageKind::Text {
                number, reply_ack, ..
            } => {
                assert_eq!(number.as_deref(), Some("AB"));
                assert_eq!(reply_ack, None);
            }
            k => panic!("{k:?}"),
        }
    }

    #[test]
    fn malformed_third_party_header_is_other() {
        for i in [
            "}X:foo".as_bytes(),
            b"}>A:x",
            "}A>\u{e4}\u{e4}\u{e4}:x".as_bytes(),
            b"}A>B,WI DE:x",
        ] {
            let k = p(i);
            assert!(matches!(k.body, Body::Other { .. }), "{i:?}");
            assert!(!k.third_party);
        }
    }
}
