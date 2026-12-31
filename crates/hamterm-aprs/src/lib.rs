//! APRS-Kern von hamterm: reine Datentypen und Verfahren, ohne I/O.

pub mod bulletin;
pub mod dupe;
pub mod emergency;
pub mod encode;
pub mod geo;
pub mod is;
pub mod message;
pub mod message_queue;
pub mod mice;
pub mod object;
pub mod parse;
pub mod passcode;
pub mod position;
pub mod query;
pub mod stations;
pub mod symbol;
pub mod telemetry;
pub mod types;

pub use emergency::{detect_text, Emergency, EmergencyKind, EmergencySign};
pub use message::{Message, MessageKind};
pub use message_queue::OutState;
pub use parse::{parse, parse_tnc2_line, tnc2, Body, Packet, PathHop};
pub use types::{PosReport, Position, Symbol};
