//! CRC-16/X.25 (Frame Check Sequence), Little-Endian angehängt.

pub fn crc16_x25(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in data {
        crc ^= u16::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0x8408
            } else {
                crc >> 1
            };
        }
    }
    crc ^ 0xFFFF
}

/// Hängt die FCS (Little-Endian) an.
pub fn append(buf: &mut Vec<u8>) {
    let c = crc16_x25(buf);
    buf.extend_from_slice(&c.to_le_bytes());
}

/// Prüft die angehängte FCS und liefert die Daten ohne FCS.
pub fn strip_checked(buf: &[u8]) -> Option<&[u8]> {
    let n = buf.len().checked_sub(2)?;
    let (data, tail) = buf.split_at(n);
    (crc16_x25(data).to_le_bytes() == [tail[0], tail[1]]).then_some(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_x25_check_value() {
        assert_eq!(crc16_x25(b"123456789"), 0x906E);
    }

    #[test]
    fn fcs_roundtrip() {
        let mut v = b"hamterm".to_vec();
        append(&mut v);
        assert_eq!(strip_checked(&v), Some(&b"hamterm"[..]));
        v[0] ^= 1;
        assert_eq!(strip_checked(&v), None);
    }

    #[test]
    fn too_short() {
        assert_eq!(strip_checked(&[1]), None);
    }

    #[test]
    fn real_capture_fcs() {
        let hex = "9e8a64b0b4a4ea9e8a64ae829e69c2f02f710d500c";
        let raw: Vec<u8> = (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect();
        assert!(strip_checked(&raw).is_some());
    }
}
