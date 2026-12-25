//! Externe Modems (ARDOP, VARA), die als eigenes TNC-Programm über TCP
//! laufen. Hier die gemeinsamen Typen; die Protokolle ([`ardop`]) sind ohne I/O, die
//! Verbindung führt [`driver`].

pub mod ardop;
pub mod driver;
pub mod launch;

pub use driver::*;
pub use launch::expand_args;

/// Befehlsport von ARDOP (Datenport = Befehlsport + 1).
pub const ARDOP_DEFAULT_PORT: u16 = 8515;
/// Bandbreiten von ARDOP in Hz.
pub const ARDOP_BANDWIDTHS: [u32; 4] = [200, 500, 1000, 2000];
/// Kleinste Zahl der Verbindungsversuche.
pub const ARDOP_ATTEMPTS_MIN: u8 = 2;
/// Größte Zahl der Verbindungsversuche.
pub const ARDOP_ATTEMPTS_MAX: u8 = 15;

/// Art des externen Modems.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum ExtModemType {
    Ardop,
    VaraHf,
    VaraFm,
}

/// Auftrag an das Modem.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExtModemCmd {
    Connect {
        local: String,
        remote: String,
    },
    Disconnect,
    Abort,
    /// Daten für die Verbindung `session` (aus
    /// [`ExtModemEvent::Connected`]); für eine andere werden sie verworfen.
    Data {
        session: u64,
        bytes: Vec<u8>,
    },
    /// Eingehende Rufe annehmen.
    Listen(bool),
}

/// Meldung des Modems.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExtModemEvent {
    Connected {
        remote: String,
        bandwidth: Option<u32>,
        /// Nummer der Verbindung, vom Treiber vergeben.
        session: u64,
    },
    /// Gerufenes eigenes Rufzeichen eines eingehenden Rufs.
    Target(String),
    Disconnected,
    Data(Vec<u8>),
    /// Noch nicht gesendete Bytes im Modem.
    Buffer(usize),
    Ptt(bool),
    Busy(bool),
    Pending,
    CancelPending,
    NewState(String),
    Fault(String),
    /// IDF-Rahmen (Kennungsaussendung).
    Id(Vec<u8>),
    /// Unbekannte Zeile bzw. Hinweis für die Debug-Ansicht.
    Info(String),
}
