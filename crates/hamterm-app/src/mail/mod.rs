//! Mail über TCP: blockierende Clients für POP3, SMTP und NNTP gegen eine
//! OpenBCM-Box, dazu Nachrichten-Parser. Kein Passwort gelangt in Fehlertexte.

pub mod conn;
pub mod crypt;
pub mod mime;
pub mod nntp;
pub mod parse;
pub mod pop3;
pub mod radio;
pub mod secure;
pub mod sevenplus;
pub mod smtp;
pub mod sync;
#[cfg(any(test, feature = "testbox"))]
pub mod testbox;
pub mod winlink;

#[cfg(test)]
mod clients_tests;
#[cfg(test)]
mod crypt_tests;
#[cfg(test)]
mod parse_tests;
#[cfg(test)]
mod secure_tests;
#[cfg(test)]
mod sync_tests;

use std::fmt;

/// Ziel eines Dienstes (Host oder IP und Port).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub host: String,
    pub port: u16,
}

impl Endpoint {
    pub fn new(host: &str, port: u16) -> Endpoint {
        Endpoint {
            host: host.to_string(),
            port,
        }
    }
}

/// Fehler der Mail-Schicht; der Text ist für die Anzeige gedacht.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MailError {
    Connect(String),
    Timeout,
    Protocol(String),
    Auth(String),
    Locked,
    Io(String),
    /// Der Text wurde vollständig gesendet, die Bestätigung der Box fehlt
    /// (Zeitüberschreitung oder Verbindung beendet): Zustellung unklar.
    Unconfirmed(String),
}

impl fmt::Display for MailError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MailError::Connect(s) => write!(f, "Verbindung fehlgeschlagen: {s}"),
            MailError::Timeout => write!(f, "Zeitüberschreitung: die Box antwortet nicht"),
            MailError::Protocol(s) => write!(f, "Protokollfehler: {s}"),
            MailError::Auth(s) => write!(f, "Anmeldung abgelehnt: {s}"),
            MailError::Locked => write!(f, "Postfach ist gesperrt (andere Sitzung aktiv)"),
            MailError::Io(s) => write!(f, "Übertragungsfehler: {s}"),
            MailError::Unconfirmed(s) => write!(
                f,
                "Zustellung unklar – bitte in der Box prüfen ({s}); \
                 die Mail wird nicht automatisch erneut gesendet"
            ),
        }
    }
}

impl std::error::Error for MailError {}

impl From<std::io::Error> for MailError {
    fn from(e: std::io::Error) -> MailError {
        match e.kind() {
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => MailError::Timeout,
            _ => MailError::Io(e.to_string()),
        }
    }
}
