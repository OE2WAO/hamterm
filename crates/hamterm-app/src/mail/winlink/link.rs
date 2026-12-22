//! Byte-Leitung für das B2F-Protokoll.
//!
//! B2F ist nach dem Handshake binär (komprimierte Blöcke), deshalb eine
//! eigene Leitung statt `BoxLink` (die arbeitet mit dekodiertem Text).
//! Umsetzungen: Telnet zum CMS (W1), später AX.25 (W2) und VARA-TCP (W3).

use std::fmt;
use std::time::Duration;

/// Fehler der Leitung.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkError {
    /// Gegenstelle hat die Verbindung beendet oder sie ist abgerissen.
    Closed,
    /// Sonstiger Fehler beim Lesen/Schreiben.
    Io(String),
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LinkError::Closed => f.write_str("Verbindung zum Winlink-Server getrennt"),
            LinkError::Io(s) => write!(f, "Fehler auf der Leitung: {s}"),
        }
    }
}

impl std::error::Error for LinkError {}

/// Rohe Byte-Leitung zur Gegenstelle.
pub trait ByteLink {
    /// Sendet `data` unverändert.
    fn send(&mut self, data: &[u8]) -> Result<(), LinkError>;
    /// Liefert die nächsten empfangenen Bytes (nie leer) oder `None`, wenn
    /// innerhalb von `wait` nichts kam. Ende der Verbindung:
    /// `Err(LinkError::Closed)`.
    fn recv(&mut self, wait: Duration) -> Result<Option<Vec<u8>>, LinkError>;
    /// Verbindung beenden.
    fn close(&mut self);
}
