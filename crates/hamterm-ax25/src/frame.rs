//! AX.25-Frames (Modulo 8): Steuerfeld, Kodierung, Monitor-Zusammenfassung.

use crate::callsign::{AddrError, Address};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Control {
    I { ns: u8, nr: u8, p: bool },
    RR { nr: u8, pf: bool },
    RNR { nr: u8, pf: bool },
    REJ { nr: u8, pf: bool },
    SABM { p: bool },
    SABME { p: bool },
    DISC { p: bool },
    UA { f: bool },
    DM { f: bool },
    FRMR { f: bool },
    UI { pf: bool },
    XID { pf: bool },
    TEST { pf: bool },
    Unknown(u8),
}

const PF: u8 = 0x10;

impl Control {
    pub fn to_byte(self) -> u8 {
        let pf = |b: bool| if b { PF } else { 0 };
        match self {
            Control::I { ns, nr, p } => ((nr & 7) << 5) | pf(p) | ((ns & 7) << 1),
            Control::RR { nr, pf: b } => ((nr & 7) << 5) | pf(b) | 0x01,
            Control::RNR { nr, pf: b } => ((nr & 7) << 5) | pf(b) | 0x05,
            Control::REJ { nr, pf: b } => ((nr & 7) << 5) | pf(b) | 0x09,
            Control::SABM { p } => 0x2F | pf(p),
            Control::SABME { p } => 0x6F | pf(p),
            Control::DISC { p } => 0x43 | pf(p),
            Control::UA { f } => 0x63 | pf(f),
            Control::DM { f } => 0x0F | pf(f),
            Control::FRMR { f } => 0x87 | pf(f),
            Control::UI { pf: b } => 0x03 | pf(b),
            Control::XID { pf: b } => 0xAF | pf(b),
            Control::TEST { pf: b } => 0xE3 | pf(b),
            Control::Unknown(b) => b,
        }
    }

    pub fn from_byte(b: u8) -> Control {
        let pf = b & PF != 0;
        let nr = b >> 5;
        if b & 1 == 0 {
            return Control::I {
                ns: (b >> 1) & 7,
                nr,
                p: pf,
            };
        }
        if b & 3 == 1 {
            return match b & 0x0F {
                0x01 => Control::RR { nr, pf },
                0x05 => Control::RNR { nr, pf },
                0x09 => Control::REJ { nr, pf },
                _ => Control::Unknown(b),
            };
        }
        match b & !PF {
            0x2F => Control::SABM { p: pf },
            0x6F => Control::SABME { p: pf },
            0x43 => Control::DISC { p: pf },
            0x63 => Control::UA { f: pf },
            0x0F => Control::DM { f: pf },
            0x87 => Control::FRMR { f: pf },
            0x03 => Control::UI { pf },
            0xAF => Control::XID { pf },
            0xE3 => Control::TEST { pf },
            _ => Control::Unknown(b),
        }
    }

    fn has_pid(self) -> bool {
        matches!(self, Control::I { .. } | Control::UI { .. })
    }

    pub(crate) fn pf_bit(self) -> bool {
        self.to_byte() & PF != 0
    }

    fn kind(self) -> &'static str {
        match self {
            Control::I { .. } => "I",
            Control::RR { .. } => "RR",
            Control::RNR { .. } => "RNR",
            Control::REJ { .. } => "REJ",
            Control::SABM { .. } => "SABM",
            Control::SABME { .. } => "SABME",
            Control::DISC { .. } => "DISC",
            Control::UA { .. } => "UA",
            Control::DM { .. } => "DM",
            Control::FRMR { .. } => "FRMR",
            Control::UI { .. } => "UI",
            Control::XID { .. } => "XID",
            Control::TEST { .. } => "TEST",
            Control::Unknown(_) => "?",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DecodeError {
    Addr(AddrError),
    MissingControl,
    MissingPid,
}

impl From<AddrError> for DecodeError {
    fn from(e: AddrError) -> Self {
        DecodeError::Addr(e)
    }
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DecodeError::Addr(e) => write!(f, "address: {e}"),
            DecodeError::MissingControl => f.write_str("missing control field"),
            DecodeError::MissingPid => f.write_str("missing PID"),
        }
    }
}

impl std::error::Error for DecodeError {}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Category {
    Info,
    Ui,
    Status,
}

#[derive(Clone, PartialEq, Eq, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FrameSummary {
    pub src: String,
    pub dst: String,
    pub via: Vec<(String, bool)>,
    #[cfg_attr(feature = "serde", serde(deserialize_with = "de_kind"))]
    pub kind: KindStr,
    pub category: Category,
    pub ns: Option<u8>,
    pub nr: Option<u8>,
    pub pf: Option<char>,
    pub pid: Option<u8>,
    pub len: usize,
}

/// Typ von `FrameSummary::kind`. Der Alias verhindert, dass serde das Feld
/// als geliehen behandelt (`'de: 'static`); gelesen wird über `de_kind`.
pub type KindStr = &'static str;

/// Bekannte Frame-Arten (Werte von `FrameSummary::kind`).
#[cfg(feature = "serde")]
const KINDS: [&str; 14] = [
    "I", "RR", "RNR", "REJ", "SABM", "SABME", "DISC", "UA", "DM", "FRMR", "UI", "XID", "TEST", "?",
];

/// Liest `kind` zurück; unbekannte Werte werden zu "?".
#[cfg(feature = "serde")]
fn de_kind<'de, D: serde::Deserializer<'de>>(d: D) -> Result<&'static str, D::Error> {
    let s = <String as serde::Deserialize>::deserialize(d)?;
    Ok(KINDS.iter().copied().find(|k| *k == s).unwrap_or("?"))
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Frame {
    pub addr: Address,
    pub control: Control,
    pub pid: Option<u8>,
    pub info: Vec<u8>,
}

impl Frame {
    /// Kodiert den Frame ohne FCS.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16 + self.info.len());
        self.addr.encode(&mut out);
        out.push(self.control.to_byte());
        if self.control.has_pid() {
            out.push(self.pid.unwrap_or(0xF0));
        }
        out.extend_from_slice(&self.info);
        out
    }

    pub fn decode(buf: &[u8]) -> Result<Frame, DecodeError> {
        let (addr, n) = Address::decode(buf)?;
        let cb = *buf.get(n).ok_or(DecodeError::MissingControl)?;
        let control = Control::from_byte(cb);
        let mut rest = &buf[n + 1..];
        let pid = if control.has_pid() {
            let (&p, r) = rest.split_first().ok_or(DecodeError::MissingPid)?;
            rest = r;
            Some(p)
        } else {
            None
        };
        Ok(Frame {
            addr,
            control,
            pid,
            info: rest.to_vec(),
        })
    }

    pub fn category(&self) -> Category {
        match self.control {
            Control::I { .. } => Category::Info,
            Control::UI { .. } => Category::Ui,
            _ => Category::Status,
        }
    }

    pub fn summary(&self) -> FrameSummary {
        let (ns, nr) = match self.control {
            Control::I { ns, nr, .. } => (Some(ns), Some(nr)),
            Control::RR { nr, .. } | Control::RNR { nr, .. } | Control::REJ { nr, .. } => {
                (None, Some(nr))
            }
            _ => (None, None),
        };
        let pf = match (self.control.pf_bit(), self.addr.command) {
            (true, true) => Some('P'),
            (true, false) => Some('F'),
            _ => None,
        };
        FrameSummary {
            src: self.addr.src.to_string(),
            dst: self.addr.dest.to_string(),
            via: self
                .addr
                .digis
                .iter()
                .map(|d| (d.call.to_string(), d.repeated))
                .collect(),
            kind: self.control.kind(),
            category: self.category(),
            ns,
            nr,
            pf,
            pid: self.pid,
            len: self.info.len(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::callsign::Callsign;
    use proptest::prelude::*;

    fn addr(dest: &str, src: &str, command: bool) -> Address {
        Address {
            dest: Callsign::parse(dest).unwrap(),
            src: Callsign::parse(src).unwrap(),
            digis: vec![],
            command,
        }
    }

    fn sample_i_frame() -> Frame {
        Frame {
            addr: addr("OE2XZR-8", "OE2WAO-1", true),
            control: Control::I {
                ns: 3,
                nr: 5,
                p: false,
            },
            pid: Some(0xF0),
            info: b"L\r".to_vec(),
        }
    }

    fn ctl(c: Control) -> u8 {
        Frame {
            addr: addr("A", "B", true),
            control: c,
            pid: None,
            info: vec![],
        }
        .encode()[14]
    }

    #[test]
    fn i_frame_roundtrip() {
        let f = sample_i_frame();
        let b = f.encode();
        assert_eq!(b[14], (5 << 5) | (3 << 1));
        assert_eq!(Frame::decode(&b).unwrap(), f);
    }

    #[test]
    fn control_bytes() {
        assert_eq!(ctl(Control::SABM { p: true }), 0x3F);
        assert_eq!(ctl(Control::UA { f: true }), 0x73);
        assert_eq!(ctl(Control::DISC { p: true }), 0x53);
        assert_eq!(ctl(Control::DM { f: true }), 0x1F);
        assert_eq!(ctl(Control::RR { nr: 2, pf: false }), 0x41);
        assert_eq!(ctl(Control::REJ { nr: 7, pf: true }), 0xF9);
        assert_eq!(ctl(Control::UI { pf: false }), 0x03);
    }

    #[test]
    fn control_byte_roundtrip_all() {
        for b in 0..=255u8 {
            assert_eq!(Control::from_byte(b).to_byte(), b);
        }
        assert_eq!(Control::from_byte(0x0D), Control::Unknown(0x0D));
    }

    #[test]
    fn ui_frame_and_missing_parts() {
        let f = Frame {
            addr: addr("CQ", "OE2WAO", true),
            control: Control::UI { pf: false },
            pid: Some(0xF0),
            info: b"hi".to_vec(),
        };
        assert_eq!(Frame::decode(&f.encode()).unwrap(), f);
        let b = f.encode();
        assert_eq!(Frame::decode(&b[..14]), Err(DecodeError::MissingControl));
        assert_eq!(Frame::decode(&b[..15]), Err(DecodeError::MissingPid));
        assert!(matches!(
            Frame::decode(&b[..5]),
            Err(DecodeError::Addr(AddrError::Truncated))
        ));
    }

    #[test]
    fn status_frame_has_no_pid() {
        let f = Frame {
            addr: addr("A", "B", true),
            control: Control::SABM { p: true },
            pid: None,
            info: vec![],
        };
        assert_eq!(f.encode().len(), 15);
        assert_eq!(Frame::decode(&f.encode()).unwrap(), f);
    }

    #[test]
    fn summary_for_monitor() {
        let s = sample_i_frame().summary();
        assert_eq!(
            (s.kind, s.ns, s.nr, s.pid, s.category),
            ("I", Some(3), Some(5), Some(0xF0), Category::Info)
        );
        assert_eq!(
            (s.src.as_str(), s.dst.as_str(), s.len),
            ("OE2WAO-1", "OE2XZR-8", 2)
        );
        assert_eq!(s.pf, None);
    }

    #[test]
    fn summary_pf_and_kinds() {
        let mut f = Frame {
            addr: addr("A", "B", true),
            control: Control::SABM { p: true },
            pid: None,
            info: vec![],
        };
        let s = f.summary();
        assert_eq!(
            (s.kind, s.pf, s.category),
            ("SABM", Some('P'), Category::Status)
        );
        f.addr.command = false;
        f.control = Control::UA { f: true };
        assert_eq!(f.summary().pf, Some('F'));
        f.control = Control::Unknown(0x0D);
        assert_eq!(f.summary().kind, "?");
        f.control = Control::RR { nr: 4, pf: false };
        let s = f.summary();
        assert_eq!((s.ns, s.nr, s.pf), (None, Some(4), None));
    }

    #[test]
    fn real_capture_decodes() {
        let hex = "9e8a64b0b4a4ea9e8a64ae829e69c2f02f710d500c";
        let raw: Vec<u8> = (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect();
        let f = Frame::decode(&raw[..raw.len() - 2]).unwrap();
        assert_eq!(f.addr.src.to_string(), "OE2WAO-4");
        assert_eq!(f.addr.dest.to_string(), "OE2XZR-5");
        assert_eq!(
            f.control,
            Control::I {
                ns: 1,
                nr: 6,
                p: false
            }
        );
        assert_eq!(f.pid, Some(0xF0));
        assert_eq!(f.info, b"/q\r");
    }

    proptest! {
        #[test]
        fn decode_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..400)) {
            let _ = Frame::decode(&bytes);
        }
    }
}
