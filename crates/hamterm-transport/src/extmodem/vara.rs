//! VARA-TNC (HF und FM) über TCP: Befehlszeilen mit `\r`, Antworten `OK` und
//! `WRONG`. Der Datenport überträgt rohe Bytes und braucht hier nichts.
//!
//! VARA ist nicht offiziell beschrieben; die Werte stammen aus fremden
//! Programmen und sind noch nicht mit einem echten Modem geprüft.

use std::collections::VecDeque;

use super::{check_call, ExtModemCmd, ExtModemEvent, VARA_CALLS_MAX, VARA_HF_BANDWIDTHS};

/// Längste Meldungszeile; was darüber liegt, wird verworfen.
const LINE_MAX: usize = 1024;

/// So viele Befehle ohne Antwort merkt sich der [`LineReader`] höchstens.
const PENDING_MAX: usize = 16;

fn listen_line(listen: bool) -> String {
    format!("LISTEN {}", if listen { "ON" } else { "OFF" })
}

/// Rufzeichen aus `calls`, die nicht mehr ins `MYCALL` passen.
pub fn dropped_calls(calls: &[String]) -> &[String] {
    calls.get(VARA_CALLS_MAX..).unwrap_or_default()
}

/// Befehle nach dem Aufbau der TCP-Verbindung. `calls`: eigene Rufzeichen
/// (höchstens 5, siehe [`dropped_calls`]). `bandwidth`: nur VARA HF, `None`
/// für VARA FM.
pub fn init_lines(
    calls: &[String],
    bandwidth: Option<u32>,
    listen: bool,
) -> Result<Vec<String>, String> {
    if calls.is_empty() {
        return Err("Kein eigenes Rufzeichen für das Modem".into());
    }
    calls.iter().try_for_each(|call| check_call(call))?;
    let used = &calls[..calls.len().min(VARA_CALLS_MAX)];
    let mut lines = vec![format!("MYCALL {}", used.join(" "))];
    if let Some(bandwidth) = bandwidth {
        if !VARA_HF_BANDWIDTHS.contains(&bandwidth) {
            return Err(format!("Bandbreite {bandwidth} gibt es bei VARA HF nicht"));
        }
        lines.push(format!("BW{bandwidth}"));
    }
    lines.push(listen_line(listen));
    Ok(lines)
}

/// Befehlszeilen (ohne `\r`) für einen Auftrag. `Data` geht über den
/// Datenport und liefert hier nichts.
pub fn cmd_lines(cmd: &ExtModemCmd) -> Result<Vec<String>, String> {
    let lines = match cmd {
        ExtModemCmd::Connect { local, remote } => {
            check_call(local)?;
            check_call(remote)?;
            vec![format!("CONNECT {local} {remote}")]
        }
        ExtModemCmd::Disconnect => vec!["DISCONNECT".to_string()],
        ExtModemCmd::Abort => vec!["ABORT".to_string()],
        ExtModemCmd::Listen(listen) => vec![listen_line(*listen)],
        ExtModemCmd::Data { .. } => Vec::new(),
    };
    Ok(lines)
}

/// Setzt die Zeilen des Befehlsports zusammen und deutet sie. Merkt sich die
/// gesendeten Befehle, um `OK` und `WRONG` zuzuordnen.
#[derive(Debug, Default)]
pub struct LineReader {
    /// Eigene Rufzeichen, für die Richtung von `CONNECTED`.
    own: Vec<String>,
    line: Vec<u8>,
    /// Zu lange Zeile: bis zum nächsten Zeilenende verwerfen.
    skipping: bool,
    /// Gesendete Befehle, auf die noch keine Antwort kam.
    pending: VecDeque<String>,
    /// Zeilen, die noch an das Modem gehen sollen.
    outbox: Vec<String>,
}

impl LineReader {
    pub fn new(own: Vec<String>) -> Self {
        Self {
            own,
            ..Self::default()
        }
    }

    /// Vermerkt einen an das Modem gesendeten Befehl (ohne `\r`).
    pub fn sent(&mut self, line: &str) {
        if self.pending.len() == PENDING_MAX {
            self.pending.pop_front();
        }
        self.pending.push_back(line.to_string());
    }

    /// Zeilen (ohne `\r`), die der Aufrufer senden und wie alle Befehle mit
    /// [`Self::sent`] vermerken soll.
    pub fn take_outbox(&mut self) -> Vec<String> {
        std::mem::take(&mut self.outbox)
    }

    pub fn push(&mut self, bytes: &[u8]) -> Vec<ExtModemEvent> {
        let mut events = Vec::new();
        for &b in bytes {
            if b == b'\r' || b == b'\n' {
                if !self.skipping {
                    let line = String::from_utf8_lossy(&self.line).into_owned();
                    self.parse_line(line.trim(), &mut events);
                }
                self.skipping = false;
                self.line.clear();
            } else if !self.skipping {
                self.line.push(b);
                if self.line.len() > LINE_MAX {
                    self.skipping = true;
                    self.line.clear();
                    events.push(ExtModemEvent::Info(
                        "Zeile vom Modem zu lang – verworfen".into(),
                    ));
                }
            }
        }
        events
    }

    fn parse_line(&mut self, line: &str, events: &mut Vec<ExtModemEvent>) {
        let words: Vec<String> = line
            .split_whitespace()
            .map(str::to_ascii_uppercase)
            .collect();
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        // Rufzeichen in der Schreibweise des Modems.
        let raw: Vec<&str> = line.split_whitespace().collect();
        let event = match words[..] {
            [] | ["IAMALIVE", ..] | ["SN", ..] | ["BITRATE", ..] | ["ENCRYPTION", ..] => return,
            ["OK"] => {
                self.pending.pop_front();
                return;
            }
            ["WRONG"] => return self.wrong(events),
            ["CONNECTED", _, _, ..] => return self.connected(raw[1], raw[2], words.get(3), events),
            ["DISCONNECTED"] => ExtModemEvent::Disconnected,
            ["PENDING"] => ExtModemEvent::Pending,
            ["CANCELPENDING"] => ExtModemEvent::CancelPending,
            ["PTT", "ON"] => ExtModemEvent::Ptt(true),
            ["PTT", "OFF"] => ExtModemEvent::Ptt(false),
            ["BUSY", "ON"] => ExtModemEvent::Busy(true),
            ["BUSY", "OFF"] => ExtModemEvent::Busy(false),
            ["BUFFER", n] => match n.parse() {
                Ok(n) => ExtModemEvent::Buffer(n),
                Err(_) => ExtModemEvent::Info(line.to_string()),
            },
            ["MISSING", "SOUNDCARD"] => {
                ExtModemEvent::Fault("VARA findet die Soundkarte nicht".into())
            }
            _ => ExtModemEvent::Info(line.to_string()),
        };
        events.push(event);
    }

    /// `CONNECTED <von> <an> [<bw>]`: Ist `von` ein eigenes Rufzeichen, war es
    /// unser Ruf, sonst ein eingehender an `an`.
    fn connected(
        &self,
        from: &str,
        to: &str,
        bandwidth: Option<&&str>,
        events: &mut Vec<ExtModemEvent>,
    ) {
        let outgoing = self.own.iter().any(|own| own.eq_ignore_ascii_case(from));
        let remote = if outgoing {
            to
        } else {
            events.push(ExtModemEvent::Target(to.to_string()));
            from
        };
        events.push(ExtModemEvent::Connected {
            remote: remote.to_string(),
            bandwidth: bandwidth.and_then(|w| w.parse().ok()),
            // Vergibt der Treiber.
            session: 0,
        });
    }

    /// `WRONG` gilt dem ältesten Befehl ohne Antwort.
    fn wrong(&mut self, events: &mut Vec<ExtModemEvent>) {
        let Some(command) = self.pending.pop_front() else {
            events.push(ExtModemEvent::Info("WRONG".into()));
            return;
        };
        let words: Vec<&str> = command.split_whitespace().collect();
        // Nimmt das Modem die Liste nicht an, bleibt das erste Rufzeichen.
        if let ["MYCALL", first, others @ ..] = &words[..] {
            if !others.is_empty() {
                self.outbox.push(format!("MYCALL {first}"));
                events.push(ExtModemEvent::Info(format!(
                    "VARA nimmt nur ein Rufzeichen an: {} nicht angemeldet",
                    others.join(", ")
                )));
                return;
            }
        }
        events.push(ExtModemEvent::Fault(format!("VARA lehnt „{command}“ ab")));
        if words.first() == Some(&"CONNECT") {
            events.push(ExtModemEvent::Disconnected);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calls(list: &[&str]) -> Vec<String> {
        list.iter().map(|c| c.to_string()).collect()
    }

    fn reader() -> LineReader {
        LineReader::new(calls(&["N0CALL", "N0CALL-7"]))
    }

    fn connected(remote: &str, bandwidth: Option<u32>) -> ExtModemEvent {
        ExtModemEvent::Connected {
            remote: remote.into(),
            bandwidth,
            session: 0,
        }
    }

    fn info(text: &str) -> ExtModemEvent {
        ExtModemEvent::Info(text.into())
    }

    fn fault(command: &str) -> ExtModemEvent {
        ExtModemEvent::Fault(format!("VARA lehnt „{command}“ ab"))
    }

    #[test]
    fn init_hf_and_fm() {
        let two = calls(&["N0CALL", "N0CALL-7"]);
        assert_eq!(
            init_lines(&two, Some(2300), false).unwrap(),
            ["MYCALL N0CALL N0CALL-7", "BW2300", "LISTEN OFF"]
        );
        assert_eq!(
            init_lines(&two, None, true).unwrap(),
            ["MYCALL N0CALL N0CALL-7", "LISTEN ON"]
        );
        let seven: Vec<String> = (1..=7).map(|n| format!("N0CALL-{n}")).collect();
        assert_eq!(
            init_lines(&seven, None, false).unwrap()[0],
            "MYCALL N0CALL-1 N0CALL-2 N0CALL-3 N0CALL-4 N0CALL-5"
        );
        assert_eq!(dropped_calls(&seven), ["N0CALL-6", "N0CALL-7"]);
        assert!(dropped_calls(&seven[..5]).is_empty());
        assert!(dropped_calls(&[]).is_empty());
        assert_eq!(
            init_lines(&[], Some(2300), false),
            Err("Kein eigenes Rufzeichen für das Modem".to_string())
        );
        assert_eq!(
            init_lines(&calls(&["N0CALL", "X Y"]), None, false),
            Err("Rufzeichen „X Y“ für das Modem ungültig".to_string())
        );
        let error = init_lines(&two, Some(1000), false).unwrap_err();
        assert!(error.contains("Bandbreite 1000"), "{error}");
    }

    #[test]
    fn commands() {
        let connect = |local: &str, remote: &str| ExtModemCmd::Connect {
            local: local.into(),
            remote: remote.into(),
        };
        assert_eq!(
            cmd_lines(&connect("N0CALL-7", "N0BOX")).unwrap(),
            ["CONNECT N0CALL-7 N0BOX"]
        );
        assert_eq!(cmd_lines(&ExtModemCmd::Disconnect).unwrap(), ["DISCONNECT"]);
        assert_eq!(cmd_lines(&ExtModemCmd::Abort).unwrap(), ["ABORT"]);
        assert_eq!(
            cmd_lines(&ExtModemCmd::Listen(true)).unwrap(),
            ["LISTEN ON"]
        );
        assert_eq!(
            cmd_lines(&ExtModemCmd::Listen(false)).unwrap(),
            ["LISTEN OFF"]
        );
        let data = ExtModemCmd::Data {
            session: 1,
            bytes: b"x".to_vec(),
        };
        assert!(cmd_lines(&data).unwrap().is_empty());
        assert!(cmd_lines(&connect("N0CALL", "N0BOX\rABORT")).is_err());
        assert!(cmd_lines(&connect("N0CALL\r", "N0BOX")).is_err());
    }

    #[test]
    fn connected_maps_direction() {
        let mut r = reader();
        assert_eq!(
            r.push(b"CONNECTED N0CALL-7 N0BOX 2300\r"),
            [connected("N0BOX", Some(2300))]
        );
        assert_eq!(
            r.push(b"CONNECTED N1ABC N0CALL\r"),
            [
                ExtModemEvent::Target("N0CALL".into()),
                connected("N1ABC", None)
            ]
        );
        assert_eq!(
            r.push(b"CONNECTED N1ABC N2XYZ\r"),
            [
                ExtModemEvent::Target("N2XYZ".into()),
                connected("N1ABC", None)
            ]
        );
        assert_eq!(
            r.push(b"connected n0call N0BOX\r"),
            [connected("N0BOX", None)]
        );
    }

    #[test]
    fn messages() {
        let mut r = reader();
        for (line, event) in [
            ("PTT ON", ExtModemEvent::Ptt(true)),
            ("PTT OFF", ExtModemEvent::Ptt(false)),
            ("ptt on", ExtModemEvent::Ptt(true)),
            ("BUSY ON", ExtModemEvent::Busy(true)),
            ("BUSY OFF", ExtModemEvent::Busy(false)),
            ("  BUFFER 42  ", ExtModemEvent::Buffer(42)),
            ("DISCONNECTED", ExtModemEvent::Disconnected),
            ("PENDING", ExtModemEvent::Pending),
            ("CANCELPENDING", ExtModemEvent::CancelPending),
            (
                "MISSING SOUNDCARD",
                ExtModemEvent::Fault("VARA findet die Soundkarte nicht".into()),
            ),
        ] {
            assert_eq!(r.push(format!("{line}\r").as_bytes()), [event], "{line}");
        }
        for line in [
            "REGISTERED N0CALL",
            "LINK REGISTERED",
            "LINK UNREGISTERED",
            "VERSION 4.8.7",
            "XYZ 1",
            "CONNECTED",
            "CONNECTED N0BOX",
            "PTT MAYBE",
            "BUSY",
            "BUFFER x",
            "MISSING",
        ] {
            assert_eq!(
                r.push(format!("{line}\r").as_bytes()),
                [info(line)],
                "{line}"
            );
        }
        for line in [
            "IAMALIVE",
            "SN 12.3",
            "BITRATE (3) 1200 bps",
            "ENCRYPTION READY",
        ] {
            assert!(r.push(format!("{line}\r").as_bytes()).is_empty(), "{line}");
        }
        assert_eq!(r.push(b"X \xff\r"), [info("X \u{FFFD}")]);
    }

    #[test]
    fn split_lines() {
        let mut r = reader();
        assert!(r.push(b"PTT O").is_empty());
        assert_eq!(
            r.push(b"N\rBUFFER 3\r"),
            [ExtModemEvent::Ptt(true), ExtModemEvent::Buffer(3)]
        );
        assert_eq!(
            r.push(b"BUFFER 1\nBUFFER 2\r\n\r\n"),
            [ExtModemEvent::Buffer(1), ExtModemEvent::Buffer(2)]
        );
        let too_long = info("Zeile vom Modem zu lang – verworfen");
        assert!(r.push(&[b'A'; 1024]).is_empty());
        assert_eq!(r.push(b"A"), std::slice::from_ref(&too_long));
        // Der Rest der Zeile gehört noch dazu.
        assert!(r.push(&[b'A'; 3000]).is_empty());
        assert_eq!(r.push(b"AA\nPTT OFF\r"), [ExtModemEvent::Ptt(false)]);
        let mut long = vec![b'B'; 1025];
        long.extend_from_slice(b"\rBUFFER 1\r");
        assert_eq!(r.push(&long), [too_long, ExtModemEvent::Buffer(1)]);
    }

    #[test]
    fn wrong_is_attributed() {
        let mut r = reader();
        assert!(r.push(b"OK\r").is_empty());
        r.sent("LISTEN ON");
        r.sent("BW2300");
        assert_eq!(r.push(b"OK\rWRONG\r"), [fault("BW2300")]);
        assert!(r.push(b"OK\r").is_empty());
        // Ohne offenen Befehl nur ein Hinweis.
        assert_eq!(r.push(b"WRONG\r"), [info("WRONG")]);
        // Höchstens 16 offene Befehle: die ältesten vier fallen heraus.
        for n in 1..=20 {
            r.sent(&format!("CMD{n}"));
        }
        assert_eq!(r.push(b"wrong\r"), [fault("CMD5")]);
        assert!(r.take_outbox().is_empty());
    }

    #[test]
    fn wrong_connect_ends_the_attempt() {
        let mut r = reader();
        r.sent("CONNECT N0CALL N0BOX");
        assert_eq!(
            r.push(b"WRONG\r"),
            [fault("CONNECT N0CALL N0BOX"), ExtModemEvent::Disconnected]
        );
    }

    #[test]
    fn wrong_mycall_falls_back_to_one_call() {
        let mut r = reader();
        r.sent("MYCALL N0CALL N0CALL-7");
        assert_eq!(
            r.push(b"WRONG\r"),
            [info(
                "VARA nimmt nur ein Rufzeichen an: N0CALL-7 nicht angemeldet"
            )]
        );
        assert_eq!(r.take_outbox(), ["MYCALL N0CALL"]);
        assert!(r.take_outbox().is_empty());
        r.sent("MYCALL N0CALL");
        assert_eq!(r.push(b"WRONG\r"), [fault("MYCALL N0CALL")]);
        assert!(r.take_outbox().is_empty());
        // Die eigenen Rufzeichen gelten weiter alle.
        assert_eq!(
            r.push(b"CONNECTED N0CALL-7 N0BOX\r"),
            [connected("N0BOX", None)]
        );
    }
}
