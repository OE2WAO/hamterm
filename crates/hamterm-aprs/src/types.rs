//! Grundtypen für APRS-Positionen und -Symbole.

use serde::{Deserialize, Serialize};

/// Geografische Position in Grad (Nord und Ost positiv).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Position {
    pub lat: f64,
    pub lon: f64,
}

/// APRS-Symbol: Tabelle `/`, `\` oder Overlay-Zeichen 0-9, A-Z, dazu der Symbolcode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Symbol {
    pub table: char,
    pub code: char,
}

/// Ein Positionsbericht mit optionalen Zusatzangaben.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PosReport {
    pub pos: Position,
    pub symbol: Symbol,
    pub course: Option<u16>,
    pub speed_kmh: Option<f32>,
    pub altitude_m: Option<i32>,
    pub comment: String,
    pub messaging: bool,
    pub timestamp: Option<String>,
}
