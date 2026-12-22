//! Mitschnitt im klassischen pcap-Format (LINKTYPE_AX25 = 3), lesbar mit
//! Wireshark. Frames werden ohne FCS geschrieben.

use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;

const LINKTYPE_AX25: u32 = 3;
const SNAPLEN: u32 = 65535;

pub struct PcapWriter {
    out: BufWriter<File>,
}

impl PcapWriter {
    /// Legt die Datei an (überschreibt) und schreibt den Dateikopf.
    pub fn create(path: &Path) -> io::Result<PcapWriter> {
        let mut out = BufWriter::new(File::create(path)?);
        out.write_all(&0xa1b2_c3d4u32.to_le_bytes())?;
        out.write_all(&2u16.to_le_bytes())?;
        out.write_all(&4u16.to_le_bytes())?;
        out.write_all(&0i32.to_le_bytes())?; // thiszone
        out.write_all(&0u32.to_le_bytes())?; // sigfigs
        out.write_all(&SNAPLEN.to_le_bytes())?;
        out.write_all(&LINKTYPE_AX25.to_le_bytes())?;
        out.flush()?;
        Ok(PcapWriter { out })
    }

    /// Schreibt einen Frame mit Zeitstempel (ms seit 1970).
    pub fn write(&mut self, time_ms: u64, frame: &[u8]) -> io::Result<()> {
        let len = frame.len().min(SNAPLEN as usize);
        let sec = (time_ms / 1000) as u32;
        let usec = ((time_ms % 1000) * 1000) as u32;
        self.out.write_all(&sec.to_le_bytes())?;
        self.out.write_all(&usec.to_le_bytes())?;
        self.out.write_all(&(len as u32).to_le_bytes())?;
        self.out.write_all(&(frame.len() as u32).to_le_bytes())?;
        self.out.write_all(&frame[..len])?;
        // Sofort auf die Platte: ein Absturz soll den Mitschnitt nicht kosten.
        self.out.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pcap_header() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("m.pcap");
        let mut w = PcapWriter::create(&p).unwrap();
        w.write(1_700_000_000_123, &[1, 2, 3]).unwrap();
        drop(w);
        let b = std::fs::read(&p).unwrap();
        assert_eq!(&b[0..4], &[0xd4, 0xc3, 0xb2, 0xa1]);
        assert_eq!(u16::from_le_bytes([b[4], b[5]]), 2);
        assert_eq!(u16::from_le_bytes([b[6], b[7]]), 4);
        assert_eq!(u32::from_le_bytes(b[20..24].try_into().unwrap()), 3);
        // Datensatz
        let r = &b[24..];
        assert_eq!(
            u32::from_le_bytes(r[0..4].try_into().unwrap()),
            1_700_000_000
        );
        assert_eq!(u32::from_le_bytes(r[4..8].try_into().unwrap()), 123_000);
        assert_eq!(u32::from_le_bytes(r[8..12].try_into().unwrap()), 3);
        assert_eq!(u32::from_le_bytes(r[12..16].try_into().unwrap()), 3);
        assert_eq!(&r[16..], &[1, 2, 3]);
    }
}
