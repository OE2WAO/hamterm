//! Unterschiede der Modemprotokolle (ARDOP, VARA HF/FM) für den Treiber.

use super::driver::ExtModemConfig;
use super::{ardop, vara, ExtModemCmd, ExtModemEvent, ExtModemType};

/// So viele Bytes gibt der Treiber VARA auf einmal an den Datenport.
const VARA_CHUNK: usize = 4096;

/// Protokoll des Modems.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Proto {
    Ardop,
    Vara { hf: bool },
}

impl Proto {
    pub(crate) fn of(modem: ExtModemType) -> Proto {
        match modem {
            ExtModemType::Ardop => Proto::Ardop,
            ExtModemType::VaraHf => Proto::Vara { hf: true },
            ExtModemType::VaraFm => Proto::Vara { hf: false },
        }
    }

    /// Befehle nach dem Aufbau der TCP-Verbindung.
    pub(crate) fn init_lines(&self, cfg: &ExtModemConfig) -> Result<Vec<String>, String> {
        match self {
            Proto::Ardop => ardop::init_lines(&cfg.calls, cfg.bandwidth, cfg.listen),
            Proto::Vara { hf } => {
                vara::init_lines(&cfg.calls, hf.then_some(cfg.bandwidth), cfg.listen)
            }
        }
    }

    /// Befehlszeilen (ohne `\r`) für einen Auftrag.
    pub(crate) fn cmd_lines(&self, cmd: &ExtModemCmd, attempts: u8) -> Result<Vec<String>, String> {
        match self {
            Proto::Ardop => ardop::cmd_lines(cmd, attempts),
            Proto::Vara { .. } => vara::cmd_lines(cmd),
        }
    }

    /// Nach dem Ende einer Verbindung: Sendepuffer des Modems leeren.
    pub(crate) fn end_lines(&self) -> &'static [&'static str] {
        match self {
            Proto::Ardop => &["PURGEBUFFER"],
            Proto::Vara { .. } => &[],
        }
    }

    /// Vor der Init-Folge, wenn eine Verbindung verloren ging.
    pub(crate) fn abort_lines(&self) -> &'static [&'static str] {
        match self {
            Proto::Ardop => &["ABORT", "PURGEBUFFER"],
            Proto::Vara { .. } => &["ABORT"],
        }
    }

    /// `Connect` setzt `MYCALL` um; danach gilt wieder das Hauptrufzeichen.
    pub(crate) fn sets_mycall_per_call(&self) -> bool {
        matches!(self, Proto::Ardop)
    }

    /// Eigene Rufzeichen, die das Modem nicht mehr annimmt.
    pub(crate) fn dropped_calls<'a>(&self, calls: &'a [String]) -> &'a [String] {
        match self {
            Proto::Ardop => ardop::dropped_aux_calls(calls),
            Proto::Vara { .. } => vara::dropped_calls(calls),
        }
    }

    /// Stücke für den Datenport.
    pub(crate) fn encode_data(&self, data: &[u8]) -> Vec<Vec<u8>> {
        match self {
            Proto::Ardop => ardop::encode_data(data),
            Proto::Vara { .. } => data.chunks(VARA_CHUNK).map(<[u8]>::to_vec).collect(),
        }
    }

    /// Leser für Befehls- und Datenport, je TCP-Verbindung neu.
    pub(crate) fn readers(&self, own: &[String]) -> (CtrlReader, DataIn) {
        match self {
            Proto::Ardop => (
                CtrlReader::Ardop(ardop::LineReader::default()),
                DataIn::Ardop(ardop::DataReader::default()),
            ),
            Proto::Vara { .. } => (
                CtrlReader::Vara(vara::LineReader::new(own.to_vec())),
                DataIn::Vara,
            ),
        }
    }
}

/// Leser des Befehlsports.
#[derive(Debug)]
pub(crate) enum CtrlReader {
    Ardop(ardop::LineReader),
    Vara(vara::LineReader),
}

impl CtrlReader {
    pub(crate) fn push(&mut self, bytes: &[u8]) -> Vec<ExtModemEvent> {
        match self {
            CtrlReader::Ardop(r) => r.push(bytes),
            CtrlReader::Vara(r) => r.push(bytes),
        }
    }

    /// Vermerkt einen gesendeten Befehl (ohne `\r`).
    pub(crate) fn sent(&mut self, line: &str) {
        match self {
            CtrlReader::Ardop(_) => {}
            CtrlReader::Vara(r) => r.sent(line),
        }
    }

    /// Zeilen, die der Leser selbst an das Modem senden will.
    pub(crate) fn take_outbox(&mut self) -> Vec<String> {
        match self {
            CtrlReader::Ardop(_) => Vec::new(),
            CtrlReader::Vara(r) => r.take_outbox(),
        }
    }
}

/// Leser des Datenports.
#[derive(Debug)]
pub(crate) enum DataIn {
    Ardop(ardop::DataReader),
    /// Rohe Bytes ohne Rahmen.
    Vara,
}

impl DataIn {
    pub(crate) fn push(&mut self, bytes: &[u8]) -> Vec<ExtModemEvent> {
        match self {
            DataIn::Ardop(r) => r.push(bytes),
            DataIn::Vara if bytes.is_empty() => Vec::new(),
            DataIn::Vara => vec![ExtModemEvent::Data(bytes.to_vec())],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vara_data_is_raw() {
        let vara = Proto::Vara { hf: false };
        assert!(vara.encode_data(&[]).is_empty());
        let chunks = vara.encode_data(&[7; 5000]);
        assert_eq!(chunks.iter().map(Vec::len).collect::<Vec<_>>(), [4096, 904]);
        let (_, mut data) = vara.readers(&[]);
        assert_eq!(data.push(b"hi"), [ExtModemEvent::Data(b"hi".to_vec())]);
        assert_eq!(Proto::of(ExtModemType::VaraHf), Proto::Vara { hf: true });
        assert_eq!(Proto::of(ExtModemType::Ardop), Proto::Ardop);
    }
}
