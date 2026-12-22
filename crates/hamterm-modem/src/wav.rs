//! Minimaler WAV-Zugriff (PCM 16 Bit) für Tests und Beispiele.

use std::io;
use std::path::Path;

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

/// Schreibt Tonwerte (−1.0…1.0) als Mono-WAV mit 16 Bit.
pub fn write_mono_i16(path: &Path, rate: u32, samples: &[f32]) -> io::Result<()> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // Mono
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for &s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32768.0)
            .round()
            .clamp(-32768.0, 32767.0) as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(path, out)
}

/// Formatkennung PCM bzw. „erweitert“ (`WAVE_FORMAT_EXTENSIBLE`, Unterformat in der GUID).
const TAG_PCM: u16 = 1;
const TAG_EXTENSIBLE: u16 = 0xFFFE;

/// Liest eine PCM-16-WAV (Mono oder Stereo, bei Stereo der linke Kanal).
/// Auch `WAVE_FORMAT_EXTENSIBLE` mit Unterformat PCM wird angenommen.
pub fn read_mono(path: &Path) -> io::Result<(u32, Vec<f32>)> {
    let b = std::fs::read(path)?;
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err(bad("keine WAV-Datei"));
    }
    let mut pos: usize = 12;
    let mut fmt: Option<(u16, u16, u32, u16)> = None;
    while pos.saturating_add(8) <= b.len() {
        let id = &b[pos..pos + 4];
        let len = u32::from_le_bytes([b[pos + 4], b[pos + 5], b[pos + 6], b[pos + 7]]) as usize;
        let body = pos + 8;
        // Längenangaben können beliebig groß sein (32-Bit-Systeme): nie überlaufen
        let end = body.saturating_add(len).min(b.len());
        if id == b"fmt " && end - body >= 16 {
            let u16_at = |o: usize| u16::from_le_bytes([b[body + o], b[body + o + 1]]);
            let rate = u32::from_le_bytes([b[body + 4], b[body + 5], b[body + 6], b[body + 7]]);
            let mut tag = u16_at(0);
            if tag == TAG_EXTENSIBLE && end - body >= 40 {
                // Die ersten zwei Bytes der Unterformat-GUID sind die Formatkennung
                tag = u16_at(24);
            }
            fmt = Some((tag, u16_at(2), rate, u16_at(14)));
        } else if id == b"data" {
            let (tag, ch, rate, bits) = fmt.ok_or_else(|| bad("fmt vor data fehlt"))?;
            if tag != TAG_PCM || bits != 16 || ch == 0 {
                return Err(bad("nur PCM mit 16 Bit unterstützt"));
            }
            let step = ch as usize * 2;
            let samples = b[body..end]
                .chunks_exact(step)
                .map(|c| f32::from(i16::from_le_bytes([c[0], c[1]])) / 32768.0)
                .collect();
            return Ok((rate, samples));
        }
        pos = body.saturating_add(len).saturating_add(len & 1);
    }
    Err(bad("data-Block fehlt"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    /// WAV mit `WAVE_FORMAT_EXTENSIBLE`, Stereo, 16 Bit, Unterformat `sub`.
    fn extensible(sub: u16, samples: &[(i16, i16)]) -> Vec<u8> {
        let data_len = (samples.len() * 4) as u32;
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(4 + 8 + 40 + 8 + data_len).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&TAG_EXTENSIBLE.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes()); // Stereo
        out.extend_from_slice(&48_000u32.to_le_bytes());
        out.extend_from_slice(&(48_000u32 * 4).to_le_bytes());
        out.extend_from_slice(&4u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(&22u16.to_le_bytes()); // cbSize
        out.extend_from_slice(&16u16.to_le_bytes()); // gültige Bits
        out.extend_from_slice(&3u32.to_le_bytes()); // Kanalmaske L+R
        out.extend_from_slice(&sub.to_le_bytes());
        out.extend_from_slice(&[
            0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71,
        ]);
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        for &(l, r) in samples {
            out.extend_from_slice(&l.to_le_bytes());
            out.extend_from_slice(&r.to_le_bytes());
        }
        out
    }

    #[test]
    fn reads_extensible_pcm() {
        let path = temp(
            "hamterm_modem_ext.wav",
            &extensible(1, &[(16384, -1), (-16384, 7)]),
        );
        let got = read_mono(&path);
        let _ = std::fs::remove_file(&path);
        let (rate, s) = got.unwrap();
        assert_eq!(rate, 48_000);
        assert_eq!(s, vec![0.5, -0.5]);
    }

    #[test]
    fn rejects_extensible_float() {
        let path = temp("hamterm_modem_ext_float.wav", &extensible(3, &[(0, 0)]));
        let got = read_mono(&path);
        let _ = std::fs::remove_file(&path);
        assert!(got.is_err());
    }

    #[test]
    fn huge_chunk_length_does_not_overflow() {
        // Unbekannter Block mit Länge 0xFFFFFFFF: darf nicht überlaufen oder abstürzen
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&100u32.to_le_bytes());
        b.extend_from_slice(b"WAVE");
        b.extend_from_slice(b"junk");
        b.extend_from_slice(&u32::MAX.to_le_bytes());
        b.extend_from_slice(&[0u8; 16]);
        let path = temp("hamterm_modem_huge.wav", &b);
        let got = read_mono(&path);
        let _ = std::fs::remove_file(&path);
        assert!(got.is_err());
    }
}
