//! Winlink: Konto in MAIL über Telnet oder ein Packet-Gateway (B2F-Protokoll).

pub mod address;
pub mod b2f;
#[cfg(any(test, feature = "testbox"))]
pub mod cmssim;
pub mod link;
pub mod lzhuf;
pub mod message;
pub mod packet;
pub mod sync;
pub mod telnet;
