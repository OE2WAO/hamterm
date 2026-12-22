//! I/O-freier AX.25-Protokollkern.

pub mod callsign;
pub mod fcs;
pub mod frame;
pub mod link;

pub use callsign::{AddrError, Address, Callsign, Digi};
pub use frame::{Category, Control, DecodeError, Frame, FrameSummary};
pub use link::{
    DisconnectReason, Link, LinkOutput, LinkParams, LinkState, LinkStats, SendId, DCD_HOLD_MAX_MS,
    DEFAULT_RADIO_BAUD, T2_MS,
};
