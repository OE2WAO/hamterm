//! Nachrichten des Datei-Kanals (`CH_FILE`) im hamterm-Modus (rein, ohne
//! I/O). Siehe `docs/protokolle/hamterm.md`, Abschnitt „Datei-Kanal“.
//!
//! Ab Modus-Version 2 trägt das Angebot die Angaben zum gesendeten Strom
//! (gepackt oder roh, Größe, Kennung) und die Annahme den Offset, ab dem
//! der Sender fortsetzt. In Version 1 bleiben die Formate wie in 5a.

use super::frame::{Block, CH_FILE, MAX_PAYLOAD};
use crate::transfer::files;

/// Höchstlänge des Dateinamens im Angebot (Bytes, UTF-8).
pub const MAX_NAME_BYTES: usize = 200;

const KIND_OFFER: u8 = 0;
const KIND_ACCEPT: u8 = 1;
const KIND_REJECT: u8 = 2;
const KIND_DATA: u8 = 3;
const KIND_END: u8 = 4;
const KIND_ABORT_TX: u8 = 5;
const KIND_ABORT_RX: u8 = 6;

/// Länge von Größe und SHA-256 vor dem Namen im Angebot (Version 1).
pub const OFFER_HEAD: usize = 4 + 32;
/// Wie `OFFER_HEAD`, dazu Flags, Stromgröße und Kennung (Version 2).
pub const OFFER_HEAD_V2: usize = OFFER_HEAD + 1 + 4 + 4;
/// Erste Modus-Version mit Strom-Angaben und Fortsetzen.
pub const VERSION_STREAM: u8 = 2;
/// Flag im Angebot: Strom ist raw-Deflate.
const FLAG_DEFLATE: u8 = 0x01;

/// Angaben zum gesendeten Strom (ab Version 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamInfo {
    /// Strom ist raw-Deflate (sonst die Datei selbst).
    pub deflate: bool,
    /// Länge des Stroms (Bytes).
    pub size: u32,
    /// Erste 4 Byte der SHA-256 über den Strom.
    pub tag: [u8; 4],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileMsg {
    /// Sender bietet eine Datei an: Größe, SHA-256 der ganzen Datei, Name;
    /// ab Version 2 mit Strom-Angaben.
    Offer {
        size: u32,
        sha256: [u8; 32],
        name: String,
        stream: Option<StreamInfo>,
    },
    /// Empfänger nimmt an; ab Version 2 mit Offset im Strom (0 = neu).
    Accept { offset: Option<u32> },
    /// Empfänger lehnt ab (Grund in Klartext).
    Reject { reason: String },
    /// Nutzdaten (1 bis `MAX_PAYLOAD` Byte).
    Data(Vec<u8>),
    /// Sender: alle Daten gesendet.
    End,
    /// Sender bricht ab.
    AbortTx,
    /// Empfänger bricht ab.
    AbortRx,
}

/// Kürzt `s` auf höchstens `max` Bytes, nur an Zeichengrenzen.
pub fn cut_chars(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = 0;
    for (i, c) in s.char_indices() {
        if i + c.len_utf8() > max {
            break;
        }
        end = i + c.len_utf8();
    }
    &s[..end]
}

impl FileMsg {
    /// Block für den Datei-Kanal mit höchstens `max` Byte Nutzdaten (über
    /// `MAX_PAYLOAD` zählt `MAX_PAYLOAD`): Namen werden auf
    /// `min(200, max − Kopf)` Byte gekürzt, Gründe auf `max`. `Data` mit
    /// mehr als `MAX_PAYLOAD` Byte ergibt einen Block, den `frame::encode`
    /// ablehnt.
    pub fn to_block(&self, max: usize) -> Block {
        let max = max.min(MAX_PAYLOAD);
        let (kind, payload) = match self {
            FileMsg::Offer {
                size,
                sha256,
                name,
                stream,
            } => {
                let head = if stream.is_some() {
                    OFFER_HEAD_V2
                } else {
                    OFFER_HEAD
                };
                let name = files::fit_name(name, MAX_NAME_BYTES.min(max.saturating_sub(head)));
                let mut p = Vec::with_capacity(head + name.len());
                p.extend_from_slice(&size.to_be_bytes());
                p.extend_from_slice(sha256);
                if let Some(s) = stream {
                    p.push(if s.deflate { FLAG_DEFLATE } else { 0 });
                    p.extend_from_slice(&s.size.to_be_bytes());
                    p.extend_from_slice(&s.tag);
                }
                p.extend_from_slice(name.as_bytes());
                (KIND_OFFER, p)
            }
            FileMsg::Accept { offset } => (
                KIND_ACCEPT,
                offset.map(|o| o.to_be_bytes().to_vec()).unwrap_or_default(),
            ),
            FileMsg::Reject { reason } => (KIND_REJECT, cut_chars(reason, max).as_bytes().to_vec()),
            FileMsg::Data(d) => (KIND_DATA, d.clone()),
            FileMsg::End => (KIND_END, Vec::new()),
            FileMsg::AbortTx => (KIND_ABORT_TX, Vec::new()),
            FileMsg::AbortRx => (KIND_ABORT_RX, Vec::new()),
        };
        Block {
            channel: CH_FILE,
            kind,
            payload,
        }
    }

    /// Liest einen Block des Datei-Kanals im Format der Modus-Version
    /// `version` (ab `VERSION_STREAM` mit Strom-Angaben und Offset).
    pub fn from_block(b: &Block, version: u8) -> Result<FileMsg, String> {
        if b.channel != CH_FILE {
            return Err(format!("Kanal {} ist nicht der Datei-Kanal", b.channel));
        }
        let v2 = version >= VERSION_STREAM;
        let p = &b.payload;
        let empty = |m: FileMsg| {
            if p.is_empty() {
                Ok(m)
            } else {
                Err(format!(
                    "Art {} mit {} B Nutzdaten (erwartet 0)",
                    b.kind,
                    p.len()
                ))
            }
        };
        match b.kind {
            KIND_OFFER => {
                let head = if v2 { OFFER_HEAD_V2 } else { OFFER_HEAD };
                if p.len() <= head || p.len() > head + MAX_NAME_BYTES {
                    return Err(format!("Angebot mit falscher Länge {} B", p.len()));
                }
                let size = u32::from_be_bytes([p[0], p[1], p[2], p[3]]);
                let mut sha256 = [0u8; 32];
                sha256.copy_from_slice(&p[4..OFFER_HEAD]);
                let stream = if v2 {
                    let flags = p[OFFER_HEAD];
                    if flags & !FLAG_DEFLATE != 0 {
                        return Err(format!("Angebot mit unbekannten Flags {flags:#04x}"));
                    }
                    let s = &p[OFFER_HEAD + 1..];
                    Some(StreamInfo {
                        deflate: flags & FLAG_DEFLATE != 0,
                        size: u32::from_be_bytes([s[0], s[1], s[2], s[3]]),
                        tag: [s[4], s[5], s[6], s[7]],
                    })
                } else {
                    None
                };
                let name = std::str::from_utf8(&p[head..])
                    .map_err(|_| "Dateiname im Angebot ist kein UTF-8".to_string())?
                    .to_string();
                Ok(FileMsg::Offer {
                    size,
                    sha256,
                    name,
                    stream,
                })
            }
            KIND_ACCEPT if v2 => match p.as_slice() {
                [a, b2, c, d] => Ok(FileMsg::Accept {
                    offset: Some(u32::from_be_bytes([*a, *b2, *c, *d])),
                }),
                _ => Err(format!("Annahme mit {} B Nutzdaten (erwartet 4)", p.len())),
            },
            KIND_ACCEPT => empty(FileMsg::Accept { offset: None }),
            KIND_REJECT => Ok(FileMsg::Reject {
                reason: String::from_utf8_lossy(p).into_owned(),
            }),
            KIND_DATA if p.is_empty() => Err("Datenblock ohne Nutzdaten".into()),
            KIND_DATA => Ok(FileMsg::Data(p.clone())),
            KIND_END => empty(FileMsg::End),
            KIND_ABORT_TX => empty(FileMsg::AbortTx),
            KIND_ABORT_RX => empty(FileMsg::AbortRx),
            k => Err(format!("Unbekannte Art {k} im Datei-Kanal")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hmode::frame::{self, OVERHEAD};

    fn all() -> Vec<FileMsg> {
        vec![
            FileMsg::Offer {
                size: 0x0102_0304,
                sha256: [7; 32],
                name: "bericht.txt".into(),
                stream: None,
            },
            FileMsg::Accept { offset: None },
            FileMsg::Reject {
                reason: "Gegenstelle nimmt keine Dateien automatisch an".into(),
            },
            FileMsg::Data(vec![0x1A, 0x68, 0, 255]),
            FileMsg::Data(vec![0xAB; MAX_PAYLOAD]),
            FileMsg::End,
            FileMsg::AbortTx,
            FileMsg::AbortRx,
        ]
    }

    fn bad(kind: u8, payload: Vec<u8>, version: u8) -> Result<FileMsg, String> {
        FileMsg::from_block(
            &Block {
                channel: CH_FILE,
                kind,
                payload,
            },
            version,
        )
    }

    #[test]
    fn filemsg_roundtrip_and_name_cut() {
        let kinds: Vec<u8> = all().iter().map(|m| m.to_block(MAX_PAYLOAD).kind).collect();
        assert_eq!(kinds, vec![0, 1, 2, 3, 3, 4, 5, 6]);
        for m in all() {
            let b = m.to_block(MAX_PAYLOAD);
            assert_eq!(b.channel, CH_FILE);
            assert!(frame::encode(&b).is_ok(), "{m:?}");
            assert_eq!(FileMsg::from_block(&b, 1), Ok(m));
        }
        // Name mit 300 Byte (Umlaute): ≤ 200 Byte, gültiges UTF-8, Endung bleibt.
        let long = format!("{}.txt", "ä".repeat(148));
        assert!(long.len() >= 300);
        let b = FileMsg::Offer {
            size: 1,
            sha256: [0; 32],
            name: long,
            stream: None,
        }
        .to_block(MAX_PAYLOAD);
        assert!(b.payload.len() <= MAX_PAYLOAD);
        assert!(b.payload.len() + OVERHEAD <= 256);
        let Ok(FileMsg::Offer { name, .. }) = FileMsg::from_block(&b, 1) else {
            panic!("kein Angebot");
        };
        assert!(name.len() <= MAX_NAME_BYTES, "{}", name.len());
        assert!(name.ends_with(".txt"), "{name}");
        // Langer Grund wird an einer Zeichengrenze gekürzt.
        let b = FileMsg::Reject {
            reason: "ö".repeat(200),
        }
        .to_block(MAX_PAYLOAD);
        assert!(b.payload.len() <= MAX_PAYLOAD);
        assert!(std::str::from_utf8(&b.payload).is_ok());
        // Falsche Längen → Err.
        assert!(bad(0, vec![0; 36], 1).is_err(), "Angebot ohne Namen");
        assert!(bad(0, vec![0; 10], 1).is_err(), "Angebot zu kurz");
        assert!(bad(1, vec![1], 1).is_err(), "Accept mit Daten");
        assert!(bad(3, vec![], 1).is_err(), "Data leer");
        assert!(bad(4, vec![0], 1).is_err(), "End mit Daten");
        assert!(bad(5, vec![0], 1).is_err());
        assert!(bad(6, vec![0], 1).is_err());
        assert!(bad(9, vec![], 1).is_err(), "unbekannte Art");
        let mut not_utf8 = vec![0; 36];
        not_utf8.extend_from_slice(&[0xFF, 0xFE]);
        assert!(bad(0, not_utf8, 1).is_err());
        let chat = Block {
            channel: 1,
            kind: 3,
            payload: vec![1],
        };
        assert!(FileMsg::from_block(&chat, 1).is_err(), "falscher Kanal");
    }

    #[test]
    fn v1_formats_unchanged() {
        // Bytes wie in 5a: OFFER = Größe | SHA-256 | Name, ACCEPT leer.
        let b = all()[0].to_block(MAX_PAYLOAD);
        assert_eq!(b.kind, 0);
        assert_eq!(&b.payload[..4], &[1, 2, 3, 4]);
        assert_eq!(&b.payload[4..36], &[7; 32]);
        assert_eq!(&b.payload[36..], b"bericht.txt");
        let b = FileMsg::Accept { offset: None }.to_block(MAX_PAYLOAD);
        assert_eq!((b.kind, b.payload.len()), (1, 0));
        // Ein kurzes Angebot im Format 1 ist für Version 2 ungültig.
        let short = FileMsg::Offer {
            size: 5,
            sha256: [1; 32],
            name: "a.b".into(),
            stream: None,
        }
        .to_block(MAX_PAYLOAD);
        assert!(FileMsg::from_block(&short, 2).is_err());
        // Leere Annahme gilt in Version 2 nicht.
        assert!(bad(1, vec![], 2).is_err());
    }

    #[test]
    fn offer_v2_roundtrip() {
        let m = FileMsg::Offer {
            size: 20_480,
            sha256: [9; 32],
            name: "bericht.txt".into(),
            stream: Some(StreamInfo {
                deflate: true,
                size: 0x0000_1234,
                tag: [0xDE, 0xAD, 0xBE, 0xEF],
            }),
        };
        let b = m.to_block(MAX_PAYLOAD);
        assert_eq!(b.kind, 0);
        assert_eq!(&b.payload[..4], &20_480u32.to_be_bytes());
        assert_eq!(&b.payload[4..36], &[9; 32]);
        assert_eq!(b.payload[36], 0x01, "Flags: deflate");
        assert_eq!(&b.payload[37..41], &[0, 0, 0x12, 0x34]);
        assert_eq!(&b.payload[41..45], &[0xDE, 0xAD, 0xBE, 0xEF]);
        assert_eq!(&b.payload[OFFER_HEAD_V2..], b"bericht.txt");
        assert_eq!(OFFER_HEAD_V2, 45);
        assert_eq!(FileMsg::from_block(&b, 2), Ok(m));
        // Roh: Flags 0.
        let raw = FileMsg::Offer {
            size: 3,
            sha256: [0; 32],
            name: "x".into(),
            stream: Some(StreamInfo {
                deflate: false,
                size: 3,
                tag: [1, 2, 3, 4],
            }),
        };
        let b = raw.to_block(MAX_PAYLOAD);
        assert_eq!(b.payload[36], 0);
        assert_eq!(FileMsg::from_block(&b, 2), Ok(raw));
        // Name auf min(200, max − 45) gekürzt.
        let long = format!("{}.txt", "ä".repeat(148));
        let m = FileMsg::Offer {
            size: 1,
            sha256: [0; 32],
            name: long,
            stream: Some(StreamInfo {
                deflate: false,
                size: 1,
                tag: [0; 4],
            }),
        };
        let full = m.to_block(MAX_PAYLOAD);
        assert!(full.payload.len() - OFFER_HEAD_V2 <= MAX_NAME_BYTES);
        assert!(full.payload.len() <= MAX_PAYLOAD);
        let small = m.to_block(122);
        assert!(small.payload.len() <= 122, "{}", small.payload.len());
        let Ok(FileMsg::Offer { name, .. }) = FileMsg::from_block(&small, 2) else {
            panic!("kein Angebot");
        };
        assert!(name.ends_with(".txt") && name.len() <= 122 - 45, "{name}");
        // Unbekannte Flags, fehlender Name → Err.
        let mut p = full.payload.clone();
        p[36] = 0x02;
        assert!(bad(0, p, 2).is_err(), "unbekanntes Flag");
        assert!(bad(0, vec![0; 45], 2).is_err(), "ohne Namen");
    }

    #[test]
    fn accept_offset_roundtrip() {
        for o in [0u32, 1, 0x0102_0304, u32::MAX] {
            let m = FileMsg::Accept { offset: Some(o) };
            let b = m.to_block(MAX_PAYLOAD);
            assert_eq!(b.kind, 1);
            assert_eq!(b.payload, o.to_be_bytes().to_vec());
            assert_eq!(FileMsg::from_block(&b, 2), Ok(m));
        }
        assert!(bad(1, vec![0; 3], 2).is_err());
        assert!(bad(1, vec![0; 5], 2).is_err());
        // In Version 1 ist eine Annahme mit Offset falsch.
        assert!(bad(1, vec![0; 4], 1).is_err());
    }
}
