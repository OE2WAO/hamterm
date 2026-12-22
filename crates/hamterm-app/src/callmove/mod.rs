//! Rufzeichen umziehen: Export und Import eines eigenen Rufzeichens.

mod export;
pub mod file;
mod import;
mod rows;

use serde::{Deserialize, Serialize};

pub use export::{collect_call, export_call};
pub use file::{
    read_call_file, write_call_file, CallFile, CallFileError, CallSecrets, LoginSecret, CALL_EXT,
};
pub use import::{apply, preview, stage, ImportPreview, ImportReport, Staged};

/// Größtgrenze einer Rufzeichen-Datei beim Lesen (Obergrenze des Inhalts
/// der Sicherungsdatei plus Platz für Kopf und Verschlüsselung).
pub const MAX_CALL_FILE: u64 = crate::backup::format::MAX_ENTRY + 1024 * 1024;

/// Anzahl der Einträge einer Rufzeichen-Datei (für die Anzeige).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub contacts: usize,
    pub logins: usize,
    pub log: usize,
    pub mails: usize,
    pub boards: usize,
    pub station_key: bool,
}

#[cfg(test)]
mod tests;
