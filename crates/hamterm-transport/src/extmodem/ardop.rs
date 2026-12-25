//! ARDOP-TNC über TCP (ardopcf): Befehlszeilen mit `\r`, Datenport mit
//! 2 Byte Länge (big-endian) je Rahmen.

use super::{ExtModemCmd, ExtModemEvent, ARDOP_ATTEMPTS_MAX, ARDOP_ATTEMPTS_MIN};

/// Längste Meldungszeile; was darüber liegt, wird verworfen.
const LINE_MAX: usize = 4096;

/// Befehle von hamterm, deren Antwortecho verschluckt wird.
const ECHOED: [&str; 11] = [
    "INITIALIZE",
    "PROTOCOLMODE",
    "ARQTIMEOUT",
    "MYCALL",
    "MYAUX",
    "ARQBW",
    "LISTEN",
    "ARQCALL",
    "DISCONNECT",
    "ABORT",
    "PURGEBUFFER",
];

fn listen_line(listen: bool) -> String {
    format!("LISTEN {}", if listen { "TRUE" } else { "FALSE" })
}

/// Rufzeichen, das gefahrlos in eine Befehlszeile darf: 1–6 Buchstaben oder
/// Ziffern, wahlweise `-` und SSID 0–15.
pub fn valid_call(s: &str) -> bool {
    let (base, ssid) = match s.split_once('-') {
        Some((base, ssid)) => (base, Some(ssid)),
        None => (s, None),
    };
    (1..=6).contains(&base.len())
        && base.bytes().all(|b| b.is_ascii_alphanumeric())
        && ssid.is_none_or(|n| {
            (1..=2).contains(&n.len())
                && n.bytes().all(|b| b.is_ascii_digit())
                && n.parse::<u8>().is_ok_and(|n| n <= 15)
        })
}

fn check_call(call: &str) -> Result<(), String> {
    if valid_call(call) {
        Ok(())
    } else {
        Err(format!("Rufzeichen „{call}“ für das Modem ungültig"))
    }
}

/// Höchstens so viele weitere Rufzeichen (`MYAUX`) nimmt ARDOP an.
const MYAUX_MAX: usize = 10;

/// Rufzeichen aus `calls`, die nicht mehr ins `MYAUX` passen.
pub fn dropped_aux_calls(calls: &[String]) -> &[String] {
    calls.get(1 + MYAUX_MAX..).unwrap_or_default()
}

/// Befehle nach dem Aufbau der TCP-Verbindung. `calls`: eigene Rufzeichen,
/// das erste wird `MYCALL`, die weiteren `MYAUX` (höchstens 10, siehe
/// [`dropped_aux_calls`]).
pub fn init_lines(calls: &[String], bandwidth: u32, listen: bool) -> Result<Vec<String>, String> {
    let Some((first, others)) = calls.split_first() else {
        return Err("Kein eigenes Rufzeichen für das Modem".into());
    };
    calls.iter().try_for_each(|call| check_call(call))?;
    let mut lines = vec![
        "INITIALIZE".to_string(),
        "PROTOCOLMODE ARQ".to_string(),
        "ARQTIMEOUT 90".to_string(),
    ];
    lines.push(format!("MYCALL {first}"));
    if !others.is_empty() {
        let aux = &others[..others.len().min(MYAUX_MAX)];
        lines.push(format!("MYAUX {}", aux.join(",")));
    }
    lines.push(format!("ARQBW {bandwidth}MAX"));
    lines.push(listen_line(listen));
    Ok(lines)
}

/// Befehlszeilen (ohne `\r`) für einen Auftrag. `Data` geht über den
/// Datenport (siehe [`encode_data`]) und liefert hier nichts.
pub fn cmd_lines(cmd: &ExtModemCmd, attempts: u8) -> Result<Vec<String>, String> {
    let lines = match cmd {
        ExtModemCmd::Connect { local, remote } => {
            check_call(local)?;
            check_call(remote)?;
            let attempts = attempts.clamp(ARDOP_ATTEMPTS_MIN, ARDOP_ATTEMPTS_MAX);
            vec![
                format!("MYCALL {local}"),
                format!("ARQCALL {remote} {attempts}"),
            ]
        }
        ExtModemCmd::Disconnect => vec!["DISCONNECT".to_string()],
        ExtModemCmd::Abort => vec!["ABORT".to_string()],
        ExtModemCmd::Listen(listen) => vec![listen_line(*listen)],
        ExtModemCmd::Data { .. } => Vec::new(),
    };
    Ok(lines)
}

/// Rahmen für den Datenport (Host → TNC).
pub fn encode_data(data: &[u8]) -> Vec<Vec<u8>> {
    data.chunks(usize::from(u16::MAX))
        .map(|chunk| {
            let mut frame = Vec::with_capacity(chunk.len() + 2);
            frame.extend_from_slice(&(chunk.len() as u16).to_be_bytes());
            frame.extend_from_slice(chunk);
            frame
        })
        .collect()
}

/// Deutet eine Meldungszeile. `None`: leer oder Antwortecho.
pub fn parse_line(line: &str) -> Option<ExtModemEvent> {
    let line = line.trim();
    if line.is_empty() {
        return None;
    }
    let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
    let rest = rest.trim();
    let first = rest.split_whitespace().next();
    if ECHOED.contains(&word) && first.is_none_or(|w| w.eq_ignore_ascii_case("now")) {
        return None;
    }
    let event = match (word, first) {
        ("CONNECTED", Some(remote)) => Some(ExtModemEvent::Connected {
            remote: remote.to_string(),
            bandwidth: rest.split_whitespace().nth(1).and_then(|w| w.parse().ok()),
            // Vergibt der Treiber.
            session: 0,
        }),
        ("TARGET", Some(call)) => Some(ExtModemEvent::Target(call.to_string())),
        ("DISCONNECTED", None) => Some(ExtModemEvent::Disconnected),
        ("BUFFER", Some(n)) => n.parse().ok().map(ExtModemEvent::Buffer),
        ("PTT", Some(v)) => parse_bool(v).map(ExtModemEvent::Ptt),
        ("BUSY", Some(v)) => parse_bool(v).map(ExtModemEvent::Busy),
        ("PENDING", None) => Some(ExtModemEvent::Pending),
        ("CANCELPENDING", None) => Some(ExtModemEvent::CancelPending),
        ("NEWSTATE", Some(state)) => Some(ExtModemEvent::NewState(state.to_string())),
        ("FAULT", Some(_)) => Some(ExtModemEvent::Fault(rest.to_string())),
        _ => None,
    };
    Some(event.unwrap_or_else(|| ExtModemEvent::Info(line.to_string())))
}

fn parse_bool(value: &str) -> Option<bool> {
    match value {
        "TRUE" => Some(true),
        "FALSE" => Some(false),
        _ => None,
    }
}

/// Setzt die Zeilen des Befehlsports aus beliebig zerteilten Lesevorgängen
/// zusammen.
#[derive(Debug, Default)]
pub struct LineReader {
    line: Vec<u8>,
    /// Zu lange Zeile: bis zum nächsten `\r` verwerfen.
    skipping: bool,
}

impl LineReader {
    pub fn push(&mut self, bytes: &[u8]) -> Vec<ExtModemEvent> {
        let mut events = Vec::new();
        for &b in bytes {
            if b == b'\r' {
                if !self.skipping {
                    events.extend(match std::str::from_utf8(&self.line) {
                        Ok(line) => parse_line(line),
                        Err(_) => Some(ExtModemEvent::Info(
                            String::from_utf8_lossy(&self.line).into_owned(),
                        )),
                    });
                }
                self.skipping = false;
                self.line.clear();
            } else if !self.skipping {
                self.line.push(b);
                if self.line.len() > LINE_MAX {
                    self.skipping = true;
                    self.line.clear();
                    events.push(ExtModemEvent::Info(format!(
                        "Zeile über {LINE_MAX} Bytes verworfen"
                    )));
                }
            }
        }
        events
    }
}

/// Setzt die Rahmen des Datenports (TNC → Host) zusammen.
#[derive(Debug, Default)]
pub struct DataReader {
    buf: Vec<u8>,
}

impl DataReader {
    pub fn push(&mut self, bytes: &[u8]) -> Vec<ExtModemEvent> {
        self.buf.extend_from_slice(bytes);
        let mut events = Vec::new();
        let mut pos = 0;
        while let Some(&[hi, lo]) = self.buf.get(pos..pos + 2) {
            let end = pos + 2 + usize::from(u16::from_be_bytes([hi, lo]));
            let Some(payload) = self.buf.get(pos + 2..end) else {
                break;
            };
            events.push(data_event(payload));
            pos = end;
        }
        self.buf.drain(..pos);
        events
    }
}

/// Rahmeninhalt: 3 Byte Kennung, dann die Daten.
fn data_event(payload: &[u8]) -> ExtModemEvent {
    let Some((kind, data)) = payload.split_at_checked(3) else {
        return ExtModemEvent::Info(format!(
            "Zu kurzer Datenrahmen ({} Bytes) verworfen",
            payload.len()
        ));
    };
    match kind {
        b"ARQ" => ExtModemEvent::Data(data.to_vec()),
        b"IDF" => ExtModemEvent::Id(data.to_vec()),
        _ => ExtModemEvent::Info(format!(
            "Datenrahmen {} ({} Bytes) verworfen",
            String::from_utf8_lossy(kind),
            data.len()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(payload: &[u8]) -> Vec<u8> {
        let mut v = (payload.len() as u16).to_be_bytes().to_vec();
        v.extend_from_slice(payload);
        v
    }

    #[test]
    fn init_sequence() {
        let calls = ["N0CALL".to_string(), "N0CALL-7".to_string()];
        assert_eq!(
            init_lines(&calls, 500, false).unwrap(),
            [
                "INITIALIZE",
                "PROTOCOLMODE ARQ",
                "ARQTIMEOUT 90",
                "MYCALL N0CALL",
                "MYAUX N0CALL-7",
                "ARQBW 500MAX",
                "LISTEN FALSE"
            ]
        );
        let one = init_lines(&calls[..1], 2000, true).unwrap();
        assert!(!one.iter().any(|l| l.starts_with("MYAUX")));
        assert_eq!(one.last().unwrap(), "LISTEN TRUE");
        let three = ["A".to_string(), "B".to_string(), "C".to_string()];
        assert!(init_lines(&three, 500, false)
            .unwrap()
            .contains(&"MYAUX B,C".to_string()));
    }

    #[test]
    fn aux_calls_are_capped() {
        let calls: Vec<String> = (0..13).map(|n| format!("N0CALL-{n}")).collect();
        let lines = init_lines(&calls, 500, false).unwrap();
        let aux = lines.iter().find(|l| l.starts_with("MYAUX ")).unwrap();
        assert_eq!(aux.split(',').count(), 10);
        assert!(aux.ends_with("N0CALL-10"), "{aux}");
        assert_eq!(dropped_aux_calls(&calls), ["N0CALL-11", "N0CALL-12"]);
        assert!(dropped_aux_calls(&calls[..11]).is_empty());
        assert!(dropped_aux_calls(&[]).is_empty());
    }

    #[test]
    fn connect_lines() {
        let connect = ExtModemCmd::Connect {
            local: "N0CALL-1".into(),
            remote: "N0BOX".into(),
        };
        assert_eq!(
            cmd_lines(&connect, 5).unwrap(),
            ["MYCALL N0CALL-1", "ARQCALL N0BOX 5"]
        );
        assert_eq!(cmd_lines(&connect, 0).unwrap()[1], "ARQCALL N0BOX 2");
        assert_eq!(cmd_lines(&connect, 99).unwrap()[1], "ARQCALL N0BOX 15");
        assert_eq!(
            cmd_lines(&ExtModemCmd::Disconnect, 5).unwrap(),
            ["DISCONNECT"]
        );
        assert_eq!(cmd_lines(&ExtModemCmd::Abort, 5).unwrap(), ["ABORT"]);
        assert_eq!(
            cmd_lines(&ExtModemCmd::Listen(true), 5).unwrap(),
            ["LISTEN TRUE"]
        );
        assert_eq!(
            cmd_lines(&ExtModemCmd::Listen(false), 5).unwrap(),
            ["LISTEN FALSE"]
        );
        assert!(cmd_lines(
            &ExtModemCmd::Data {
                session: 1,
                bytes: b"x".to_vec()
            },
            5
        )
        .unwrap()
        .is_empty());
    }

    #[test]
    fn call_check() {
        for ok in ["N0CALL", "n0call-7", "N0BOX-15"] {
            assert!(valid_call(ok), "{ok:?}");
        }
        for bad in [
            "",
            "N0CALL\r",
            "N0CALL\n",
            "N0 CALL",
            "A,B",
            "N0CALL-16",
            "N0CALL-",
            "N0CALL-+1",
            "-1",
            "TOOLONGCALL",
        ] {
            assert!(!valid_call(bad), "{bad:?}");
        }
    }

    #[test]
    fn invalid_calls_are_rejected() {
        for (local, remote) in [("N0CALL", "N0BOX\rABORT"), ("N0 CALL", "N0BOX")] {
            let connect = ExtModemCmd::Connect {
                local: local.into(),
                remote: remote.into(),
            };
            assert!(cmd_lines(&connect, 5).is_err(), "{local:?} {remote:?}");
        }
        let calls = ["N0CALL".to_string(), "X,Y".to_string()];
        assert_eq!(
            init_lines(&calls, 500, false),
            Err("Rufzeichen „X,Y“ für das Modem ungültig".to_string())
        );
        assert_eq!(
            init_lines(&[], 500, false),
            Err("Kein eigenes Rufzeichen für das Modem".to_string())
        );
    }

    #[test]
    fn data_frame_out() {
        assert_eq!(encode_data(b"hi"), [vec![0, 2, b'h', b'i']]);
        assert!(encode_data(b"").is_empty());
        let frames = encode_data(&vec![7u8; 70_000]);
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].len(), 2 + 65_535);
        assert_eq!(&frames[0][..2], &[0xFF, 0xFF]);
        assert_eq!(frames[1].len(), 2 + 4465);
        assert_eq!(&frames[1][..2], &4465u16.to_be_bytes());
    }

    #[test]
    fn data_frame_in_split() {
        let mut reader = DataReader::default();
        let mut events = Vec::new();
        for b in [0, 5, b'A', b'R', b'Q', b'h', b'i'] {
            events.extend(reader.push(&[b]));
        }
        assert_eq!(events, [ExtModemEvent::Data(b"hi".to_vec())]);

        let mut two = frame(b"ARQab");
        two.extend(frame(b"IDFID: N0CALL"));
        assert_eq!(
            reader.push(&two),
            [
                ExtModemEvent::Data(b"ab".to_vec()),
                ExtModemEvent::Id(b"ID: N0CALL".to_vec())
            ]
        );
    }

    #[test]
    fn data_frame_in_other_kinds() {
        let mut reader = DataReader::default();
        for payload in [&b"FECxy"[..], b"ERRxy", b"ZZZxy", b"AB", b""] {
            let events = reader.push(&frame(payload));
            assert!(
                matches!(events[..], [ExtModemEvent::Info(_)]),
                "{payload:?}: {events:?}"
            );
        }
        // Danach weiter im Takt.
        assert_eq!(
            reader.push(&frame(b"ARQok")),
            [ExtModemEvent::Data(b"ok".to_vec())]
        );
    }

    #[test]
    fn lines_split() {
        let mut reader = LineReader::default();
        assert_eq!(
            reader.push(b"BUFFER 12\rPTT TR"),
            [ExtModemEvent::Buffer(12)]
        );
        assert_eq!(reader.push(b"UE\r"), [ExtModemEvent::Ptt(true)]);
        assert_eq!(
            reader.push(
                b"CONNECTED N0BOX 500\rDISCONNECTED\rTARGET N0CALL-7\rBUSY FALSE\r\
                  FAULT Not from state DISC\rNEWSTATE IRS\rPENDING\rCANCELPENDING\rXYZ 1\r"
            ),
            [
                ExtModemEvent::Connected {
                    remote: "N0BOX".into(),
                    bandwidth: Some(500),
                    session: 0
                },
                ExtModemEvent::Disconnected,
                ExtModemEvent::Target("N0CALL-7".into()),
                ExtModemEvent::Busy(false),
                ExtModemEvent::Fault("Not from state DISC".into()),
                ExtModemEvent::NewState("IRS".into()),
                ExtModemEvent::Pending,
                ExtModemEvent::CancelPending,
                ExtModemEvent::Info("XYZ 1".into()),
            ]
        );
        assert!(reader.push(b"\r\r\n\r").is_empty());
    }

    #[test]
    fn echoes_are_swallowed() {
        for line in [
            "MYCALL now N0CALL",
            "LISTEN now FALSE",
            "ARQBW now 500MAX",
            "INITIALIZE",
            "ABORT",
            "",
        ] {
            assert_eq!(parse_line(line), None, "{line}");
        }
    }

    #[test]
    fn broken_values_become_info() {
        for line in ["BUFFER x", "PTT MAYBE", "BUSY", "CONNECTED", "TARGET"] {
            assert_eq!(
                parse_line(line),
                Some(ExtModemEvent::Info(line.into())),
                "{line}"
            );
        }
        assert_eq!(
            parse_line("CONNECTED N0BOX"),
            Some(ExtModemEvent::Connected {
                remote: "N0BOX".into(),
                bandwidth: None,
                session: 0
            })
        );
    }

    #[test]
    fn invalid_utf8() {
        let mut reader = LineReader::default();
        let events = reader.push(b"TARGET \xff\r");
        assert_eq!(events, [ExtModemEvent::Info("TARGET \u{FFFD}".into())]);
    }

    #[test]
    fn overlong_line() {
        let mut reader = LineReader::default();
        let events = reader.push(&[b'A'; 5000]);
        assert!(matches!(events[..], [ExtModemEvent::Info(_)]), "{events:?}");
        // Der Rest der Zeile gehört noch dazu und wird mit verworfen.
        assert!(reader.push(&[b'A'; 5000]).is_empty());
        assert_eq!(reader.push(b"AA\rPTT TRUE\r"), [ExtModemEvent::Ptt(true)]);
        // Auch mit `\r` im selben Lesevorgang.
        let mut long = vec![b'B'; 4097];
        long.extend_from_slice(b"\rBUFFER 1\r");
        let events = reader.push(&long);
        assert!(
            matches!(
                events[..],
                [ExtModemEvent::Info(_), ExtModemEvent::Buffer(1)]
            ),
            "{events:?}"
        );
    }
}
