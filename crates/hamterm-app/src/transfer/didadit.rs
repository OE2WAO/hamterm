//! DIDADIT-Codec (OpenBCM-kompatibel, Spec 0.9.1): Blockrahmen mit
//! SLIP-Stuffing und CRC-THP, INFO/START-Textblöcke, DATA/REQ-Nutzlasten
//! und MD5. Reiner Codec ohne I/O; Protokollwerte siehe
//! `docs/protokolle/didadit.md`.

use md5::{Digest, Md5};

use super::autobin::crc_thp;

pub const FEND: u8 = 0xC0;
const FESC: u8 = 0xDB;
const TFEND: u8 = 0xDC;
const TFESC: u8 = 0xDD;
/// Obergrenze für einen entstuften Block (Typ + MD5 + Nutzdaten + CRC).
const MAX_BLOCK: usize = 16 * 1024;
const VERSION: &str = "0.9.1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockType {
    Info = 1,
    Start = 2,
    Err = 3,
    Data = 4,
    Fin = 5,
    Req = 6,
    FinAck = 7,
    EchoReq = 9,
    EchoRep = 10,
    Abort = 11,
}

/// Blocktypen, deren Nutzbytes mit dem 16-Byte-MD5 beginnen.
fn has_md5(typ: u16) -> bool {
    matches!(typ, 3 | 4 | 5 | 6 | 7 | 11)
}

pub fn md5_bytes(data: &[u8]) -> [u8; 16] {
    Md5::digest(data).into()
}

/// MD5 als Kleinbuchstaben-Hex (INFO-Zeile `MD5=`).
pub fn md5_hex(data: &[u8]) -> String {
    md5_bytes(data).iter().map(|x| format!("{x:02x}")).collect()
}

/// MD5 über mehrere Stücke.
#[derive(Default)]
pub struct Md5Stream(Md5);

impl Md5Stream {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn update(&mut self, d: &[u8]) {
        self.0.update(d);
    }
    pub fn finish(self) -> [u8; 16] {
        self.0.finalize().into()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub typ: u16,
    pub md5: Option<[u8; 16]>,
    pub data: Vec<u8>,
}

fn push_stuffed(out: &mut Vec<u8>, b: u8) {
    match b {
        FEND => out.extend_from_slice(&[FESC, TFEND]),
        FESC => out.extend_from_slice(&[FESC, TFESC]),
        _ => out.push(b),
    }
}

/// Block auf dem Draht inkl. beider FEND; `md5` nur bei Typen mit MD5-Feld.
pub fn encode_block(t: BlockType, md5: Option<&[u8; 16]>, data: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(data.len() + 20);
    body.extend_from_slice(&(t as u16).to_le_bytes());
    if let Some(m) = md5 {
        body.extend_from_slice(m);
    }
    body.extend_from_slice(data);
    let crc = crc_thp(0, &body);
    body.extend_from_slice(&crc.to_le_bytes());
    let mut out = Vec::with_capacity(body.len() + 8);
    out.push(FEND);
    for b in body {
        push_stuffed(&mut out, b);
    }
    out.push(FEND);
    out
}

/// Zustandsbehafteter Leser: entstuft und prüft Blöcke aus einem Bytestrom.
#[derive(Default)]
pub struct BlockReader {
    buf: Vec<u8>,
    escape: bool,
    overflow: bool,
    bad_escape: bool,
}

impl BlockReader {
    /// Liest bis einschließlich des FEND, das den nächsten gültigen Block
    /// abschließt; (verbrauchte Bytes, Block). Leere, zu kurze,
    /// CRC-fehlerhafte, ungültig escapte oder zu lange (>16 KiB) Blöcke
    /// werden still verworfen (weiterlesen).
    pub fn feed_one(&mut self, data: &[u8]) -> (usize, Option<Block>) {
        for (i, &b) in data.iter().enumerate() {
            if b == FEND {
                let block = self.finish_block();
                self.buf.clear();
                self.escape = false;
                self.overflow = false;
                self.bad_escape = false;
                if block.is_some() {
                    return (i + 1, block);
                }
                continue;
            }
            let v = if self.escape {
                self.escape = false;
                match b {
                    TFEND => FEND,
                    TFESC => FESC,
                    _ => {
                        self.bad_escape = true;
                        continue;
                    }
                }
            } else if b == FESC {
                self.escape = true;
                continue;
            } else {
                b
            };
            if self.buf.len() >= MAX_BLOCK {
                self.overflow = true;
                self.buf.clear();
            } else if !self.overflow {
                self.buf.push(v);
            }
        }
        (data.len(), None)
    }

    fn finish_block(&self) -> Option<Block> {
        if self.overflow || self.bad_escape || self.escape || self.buf.len() < 4 {
            return None;
        }
        let (body, crc) = self.buf.split_at(self.buf.len() - 2);
        if crc_thp(0, body) != u16::from_le_bytes([crc[0], crc[1]]) {
            return None;
        }
        let typ = u16::from_le_bytes([body[0], body[1]]);
        let rest = &body[2..];
        if !has_md5(typ) {
            return Some(Block {
                typ,
                md5: None,
                data: rest.to_vec(),
            });
        }
        if rest.len() < 16 {
            // ABORT ohne MD5 (Spec) tolerieren, alles andere ist ungültig.
            return (typ == 11).then(|| Block {
                typ,
                md5: None,
                data: Vec::new(),
            });
        }
        let mut m = [0u8; 16];
        m.copy_from_slice(&rest[..16]);
        Some(Block {
            typ,
            md5: Some(m),
            data: rest[16..].to_vec(),
        })
    }
}

/// `TAG=WERT`-Zeilen (CR-getrennt, ISO-8859-1); Tags in Kleinschreibung.
/// Eine Zeile ohne `=` oder `CR` beendet das Parsen.
fn parse_tags(data: &[u8]) -> Vec<(String, String)> {
    let latin1 = |b: &[u8]| b.iter().map(|&c| char::from(c)).collect::<String>();
    let mut out = Vec::new();
    let mut rest = data;
    while let (Some(eq), Some(cr)) = (
        rest.iter().position(|&b| b == b'='),
        rest.iter().position(|&b| b == b'\r'),
    ) {
        if eq > cr {
            break;
        }
        out.push((
            latin1(&rest[..eq]).to_ascii_lowercase(),
            latin1(&rest[eq + 1..cr]),
        ));
        rest = &rest[cr + 1..];
    }
    out
}

fn tag<'a>(tags: &'a [(String, String)], name: &str) -> Option<&'a str> {
    tags.iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

fn latin1_bytes(s: &str) -> Vec<u8> {
    s.chars()
        .map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?'))
        .collect()
}

/// Inhalt des INFO-Blocks. `blocksize` 0 = nicht angegeben.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Info {
    pub filename: String,
    pub path: String,
    pub size: u64,
    pub md5: String,
    pub time: u64,
    pub blocksize: u32,
}

impl Info {
    pub fn to_data(&self) -> Vec<u8> {
        let s = format!(
            "FILENAME={}\rPATH={}\rSIZE={}\rMD5={}\rTIME={}\rBLOCKSIZE={}\rVERSION={VERSION}\r",
            self.filename, self.path, self.size, self.md5, self.time, self.blocksize
        );
        latin1_bytes(&s)
    }

    /// FILENAME und SIZE sind Pflicht; der Name wird auf den Basisnamen
    /// (nach letztem `/` oder `\`) gekürzt.
    pub fn parse(data: &[u8]) -> Option<Info> {
        let t = parse_tags(data);
        let full = tag(&t, "filename")?;
        let size = tag(&t, "size")?.trim().parse().ok()?;
        let filename = full.rsplit(['/', '\\']).next().unwrap_or(full).to_string();
        Some(Info {
            filename,
            path: tag(&t, "path").unwrap_or("").to_string(),
            size,
            md5: tag(&t, "md5").unwrap_or("").to_ascii_lowercase(),
            time: tag(&t, "time")
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(0),
            blocksize: tag(&t, "blocksize")
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(0),
        })
    }
}

/// Inhalt des START-Blocks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Start {
    pub offset: u64,
    pub blocksize: Option<u32>,
}

impl Start {
    pub fn to_data(&self) -> Vec<u8> {
        let mut s = format!("OFFSET={}\r", self.offset);
        if let Some(b) = self.blocksize {
            s.push_str(&format!("BLOCKSIZE={b}\r"));
        }
        s.push_str(&format!("VERSION={VERSION}\r"));
        s.into_bytes()
    }

    pub fn parse(data: &[u8]) -> Option<Start> {
        let t = parse_tags(data);
        Some(Start {
            offset: tag(&t, "offset")?.trim().parse().ok()?,
            blocksize: tag(&t, "blocksize").and_then(|v| v.trim().parse().ok()),
        })
    }
}

/// DATA-Nutzlast: OFFSET(4 LE) LEN(2 LE) DATA.
pub fn data_payload(offset: u32, chunk: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(chunk.len() + 6);
    v.extend_from_slice(&offset.to_le_bytes());
    v.extend_from_slice(&u16::try_from(chunk.len()).unwrap_or(u16::MAX).to_le_bytes());
    v.extend_from_slice(chunk);
    v
}

/// Offset und Daten; die Länge kommt aus dem Block (len-6), nicht aus LEN.
pub fn parse_data(payload: &[u8]) -> Option<(u32, &[u8])> {
    if payload.len() < 6 {
        return None;
    }
    let off = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
    Some((off, &payload[6..]))
}

/// REQ-Nutzlast: Paare (OFFSET u32 LE, LEN u32 LE).
pub fn req_payload(ranges: &[(u32, u32)]) -> Vec<u8> {
    ranges
        .iter()
        .flat_map(|(o, l)| o.to_le_bytes().into_iter().chain(l.to_le_bytes()))
        .collect()
}

pub fn parse_req(p: &[u8]) -> Vec<(u32, u32)> {
    p.as_chunks::<8>()
        .0
        .iter()
        .map(|c| {
            (
                u32::from_le_bytes([c[0], c[1], c[2], c[3]]),
                u32::from_le_bytes([c[4], c[5], c[6], c[7]]),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELLO_MD5: &str = "5d41402abc4b2a76b9719d911017c592";

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    fn md5() -> [u8; 16] {
        md5_bytes(b"hello")
    }

    const INFO_HEX: &str = "c0010046494c454e414d453d68656c6c6f2e7478740d504154483d0d53495a453d350d4d44353d35643431343032616263346232613736623937313964393131303137633539320d54494d453d313030303030303030300d424c4f434b53495a453d343039360d56455253494f4e3d302e392e310d888dc0";

    fn hello_info() -> Info {
        Info {
            filename: "hello.txt".into(),
            path: String::new(),
            size: 5,
            md5: HELLO_MD5.into(),
            time: 1_000_000_000,
            blocksize: 4096,
        }
    }

    fn vectors() -> Vec<(&'static str, String, Block)> {
        let m = Some(md5());
        let b = |typ, md5, data: &[u8]| Block {
            typ,
            md5,
            data: data.to_vec(),
        };
        vec![
            ("echoreq", "c009000009c0".into(), b(9, None, b"")),
            ("abort", format!("c00b00{HELLO_MD5}c639c0"), b(11, m, b"")),
            ("fin", format!("c00500{HELLO_MD5}f8e8c0"), b(5, m, b"")),
            ("finack", format!("c00700{HELLO_MD5}91a8c0"), b(7, m, b"")),
            (
                "req",
                format!("c00600{HELLO_MD5}00000000050000002674c0"),
                b(6, m, &unhex("0000000005000000")),
            ),
            (
                "data",
                format!("c00400{HELLO_MD5}00000000050068656c6c6f1485c0"),
                b(4, m, &unhex("00000000050068656c6c6f")),
            ),
            (
                "stuffed",
                format!("c00400{HELLO_MD5}000000000300dbdcdbdd41d623c0"),
                b(4, m, &unhex("000000000300c0db41")),
            ),
            ("info", INFO_HEX.into(), b(1, None, &hello_info().to_data())),
        ]
    }

    #[test]
    fn crc_matches_thp() {
        assert_eq!(crc_thp(0, b"123456789"), 0xBEEF);
    }

    #[test]
    fn md5_hello() {
        assert_eq!(md5_hex(b"hello"), HELLO_MD5);
        let mut s = Md5Stream::new();
        s.update(b"he");
        s.update(b"l");
        s.update(b"lo");
        assert_eq!(s.finish(), md5());
    }

    #[test]
    fn encode_vectors() {
        let m = md5();
        assert_eq!(
            encode_block(BlockType::EchoReq, None, &[]),
            unhex("c009000009c0")
        );
        assert_eq!(
            encode_block(BlockType::Abort, Some(&m), &[]),
            unhex(&format!("c00b00{HELLO_MD5}c639c0"))
        );
        assert_eq!(
            encode_block(BlockType::Fin, Some(&m), &[]),
            unhex(&format!("c00500{HELLO_MD5}f8e8c0"))
        );
        assert_eq!(
            encode_block(BlockType::FinAck, Some(&m), &[]),
            unhex(&format!("c00700{HELLO_MD5}91a8c0"))
        );
        assert_eq!(
            encode_block(BlockType::Req, Some(&m), &req_payload(&[(0, 5)])),
            unhex(&format!("c00600{HELLO_MD5}00000000050000002674c0"))
        );
        assert_eq!(
            encode_block(BlockType::Data, Some(&m), &data_payload(0, b"hello")),
            unhex(&format!("c00400{HELLO_MD5}00000000050068656c6c6f1485c0"))
        );
        assert_eq!(
            encode_block(
                BlockType::Data,
                Some(&m),
                &data_payload(0, &[0xC0, 0xDB, 0x41])
            ),
            unhex(&format!("c00400{HELLO_MD5}000000000300dbdcdbdd41d623c0"))
        );
    }

    #[test]
    fn encode_start_and_info() {
        let s = Start {
            offset: 0,
            blocksize: Some(4096),
        };
        assert_eq!(
            encode_block(BlockType::Start, None, &s.to_data()),
            unhex("c002004f46465345543d300d424c4f434b53495a453d343039360d56455253494f4e3d302e392e310d74d0c0")
        );
        assert_eq!(
            encode_block(BlockType::Info, None, &hello_info().to_data()),
            unhex(INFO_HEX)
        );
    }

    #[test]
    fn read_vectors_bytewise() {
        for (name, hexs, want) in vectors() {
            let mut r = BlockReader::default();
            let mut got = None;
            for b in unhex(&hexs) {
                let (n, blk) = r.feed_one(&[b]);
                assert_eq!(n, 1);
                if blk.is_some() {
                    got = blk;
                }
            }
            assert_eq!(got, Some(want), "{name}");
        }
    }

    #[test]
    fn double_fend_and_leftover() {
        let mut r = BlockReader::default();
        assert_eq!(r.feed_one(&[FEND, FEND, FEND]), (3, None));
        let mut wire = unhex("c009000009c0");
        wire.extend_from_slice(&[1, 2, 3]);
        let (n, b) = r.feed_one(&wire);
        assert_eq!(n, 6);
        assert!(n < wire.len());
        assert_eq!(b.unwrap().typ, 9);
    }

    #[test]
    fn crc_error_is_dropped_then_next_read() {
        let mut wire = unhex("c009000009c0");
        wire[4] ^= 1;
        wire.extend(unhex("c009000009c0"));
        let mut r = BlockReader::default();
        let (n, b) = r.feed_one(&wire);
        assert_eq!(n, wire.len());
        assert_eq!(b.unwrap().typ, 9);
    }

    #[test]
    fn invalid_escape_dropped() {
        let mut r = BlockReader::default();
        let (_, b) = r.feed_one(&unhex("c009db4100c0"));
        assert!(b.is_none());
        let (_, b) = r.feed_one(&unhex("c009000009c0"));
        assert_eq!(b.unwrap().typ, 9);
    }

    #[test]
    fn abort_without_md5() {
        let wire = encode_block(BlockType::Abort, None, &[]);
        let (_, b) = BlockReader::default().feed_one(&wire);
        assert_eq!(
            b,
            Some(Block {
                typ: 11,
                md5: None,
                data: vec![]
            })
        );
    }

    #[test]
    fn oversized_block_dropped() {
        let mut wire = vec![FEND];
        wire.extend(std::iter::repeat_n(0x41u8, 20_000));
        wire.push(FEND);
        wire.extend(unhex("c009000009c0"));
        let mut r = BlockReader::default();
        let (n, b) = r.feed_one(&wire);
        assert_eq!(n, wire.len());
        assert_eq!(b.unwrap().typ, 9);
    }

    #[test]
    fn info_parse_tolerant() {
        let i = Info::parse(b"filename=a\\b\\c.txt\rSIZE=7\r").unwrap();
        assert_eq!(i.filename, "c.txt");
        assert_eq!(i.size, 7);
        assert!(Info::parse(b"FILENAME=x\rPATH=\r").is_none());
        let i = Info::parse(b"FILENAME=/x/y.bin\rSIZE=1\rMD5=ABC\r").unwrap();
        assert_eq!((i.filename.as_str(), i.md5.as_str()), ("y.bin", "abc"));
        assert_eq!(Info::parse(&hello_info().to_data()), Some(hello_info()));
    }

    #[test]
    fn start_parse() {
        let s = Start::parse(b"OFFSET=12\rBLOCKSIZE=1024\rVERSION=0.9.1\r").unwrap();
        assert_eq!((s.offset, s.blocksize), (12, Some(1024)));
        assert!(Start::parse(b"BLOCKSIZE=1\r").is_none());
        assert_eq!(Start::parse(b"OFFSET=0\r").unwrap().blocksize, None);
    }

    #[test]
    fn data_and_req_roundtrip() {
        let p = data_payload(70_000, b"abc");
        assert_eq!(parse_data(&p), Some((70_000, &b"abc"[..])));
        // Länge aus dem Block, nicht aus LEN
        let mut q = p.clone();
        q[4] = 99;
        assert_eq!(parse_data(&q).unwrap().1, b"abc");
        assert!(parse_data(&[0; 5]).is_none());
        let r = [(0, 5), (4096, 100)];
        assert_eq!(parse_req(&req_payload(&r)), r);
    }
}
