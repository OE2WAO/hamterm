//! Externe Modems (ARDOP, VARA), die als eigenes TNC-Programm über TCP
//! laufen. Hier die gemeinsamen Typen; die Protokolle ([`ardop`], [`vara`]) sind ohne I/O, die
//! Verbindung führt [`driver`].

pub mod ardop;
pub mod driver;
pub mod launch;
mod proto;
pub mod vara;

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

/// Befehlsport von VARA (Datenport = Befehlsport + 1).
pub const VARA_DEFAULT_PORT: u16 = 8300;
/// Bandbreiten von VARA HF in Hz; bei VARA FM stellt man sie in VARA ein.
pub const VARA_HF_BANDWIDTHS: [u32; 3] = [500, 2300, 2750];
/// Vorgabe der Bandbreite von VARA HF.
pub const VARA_HF_DEFAULT_BANDWIDTH: u32 = 2300;
/// Höchstens so viele eigene Rufzeichen nimmt VARA an.
pub const VARA_CALLS_MAX: usize = 5;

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
