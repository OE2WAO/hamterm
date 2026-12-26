//! AutoBIN: Kopfzeile `#BIN#…`, CRC-THP (wie OpenBCM `crc.cpp`) und
//! DOS-Zeitstempel.

use chrono::{Datelike, NaiveDate, NaiveDateTime, Timelike};

/// CCITT-Tabelle (Polynom 0x1021), wie `crctab.h` von OpenBCM.
const CCITT: [u16; 256] = {
    let mut t = [0u16; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = (i as u16) << 8;
        let mut k = 0;
        while k < 8 {
            c = if c & 0x8000 != 0 {
                (c << 1) ^ 0x1021
            } else {
                c << 1
            };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
};

/// CRC-THP fortschreiben: `crc = T[crc >> 8] ^ ((crc << 8) | byte)`, Start 0.
pub fn crc_thp(crc: u16, data: &[u8]) -> u16 {
    data.iter().fold(crc, |crc, &b| {
        CCITT[usize::from(crc >> 8)] ^ ((crc << 8) | u16::from(b))
    })
}

/// Inhalt einer AutoBIN-Kopfzeile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinHeader {
    pub len: u64,
    pub crc: Option<u16>,
    pub dos_time: Option<u32>,
    /// Name wie empfangen (kann Pfadanteile enthalten, siehe `files::safe_name`).
    pub name: String,
}

impl BinHeader {
    /// Liest eine Kopfzeile (ohne CR/LF). `None`, wenn sie nicht mit
    /// `#BIN#<Ziffern>` beginnt. Weitere Felder in beliebiger Reihenfolge:
    /// `|` CRC dezimal, `$` DOS-Zeit hex, sonst Name. Folgen auf den Namen
    /// weitere Felder ohne `|` und `$`, gehören sie zum Namen (`C#.pdf`,
    /// das `#` darin trennt keine Felder). Unlesbare CRC/Zeit fallen weg.
    pub fn parse(line: &str) -> Option<BinHeader> {
        let rest = line.trim_end_matches(['\r', '\n']).strip_prefix("#BIN#")?;
        let mut fields = rest.split('#');
        let len_field = fields.next()?;
        if len_field.is_empty() || !len_field.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let len = len_field.parse().ok()?;
        let mut header = BinHeader {
            len,
            crc: None,
            dos_time: None,
            name: String::new(),
        };
        // Der Name hat begonnen; er kann mit `#` anfangen (leeres Feld).
        let mut named = false;
        for field in fields {
            if let Some(v) = field.strip_prefix('|') {
                header.crc = v.trim().parse().ok();
            } else if let Some(v) = field.strip_prefix('$') {
                header.dos_time = u32::from_str_radix(v.trim(), 16).ok();
            } else {
                if named {
                    header.name.push('#');
                }
                header.name.push_str(field);
                named = true;
            }
        }
        if header.name.trim().is_empty() {
            header.name.clear();
        }
        Some(header)
    }

    /// Kopfzeile zum Senden (ohne CR):
    /// `#BIN#<len>#|<crc:05>#$<dos:08X>#<name>`; fehlende Felder entfallen.
    pub fn format(&self) -> String {
        let mut s = format!("#BIN#{}", self.len);
        if let Some(crc) = self.crc {
            s.push_str(&format!("#|{crc:05}"));
        }
        if let Some(t) = self.dos_time {
            s.push_str(&format!("#${t:08X}"));
        }
        if !self.name.is_empty() {
            s.push('#');
            s.push_str(&self.name);
        }
        s
    }
}

/// DOS-Zeitstempel: hohe 16 Bit Datum `(Jahr-1980)<<9 | Monat<<5 | Tag`,
/// niedrige Zeit `Std<<11 | Min<<5 | Sek/2`. Jahre außerhalb 1980..=2107
/// werden auf den Rand gesetzt.
pub fn dos_time(t: NaiveDateTime) -> u32 {
    let (year, month, day, hour, min, sec) = if t.year() < 1980 {
        (1980, 1, 1, 0, 0, 0)
    } else if t.year() > 2107 {
        (2107, 12, 31, 23, 59, 58)
    } else {
        (
            t.year() as u32,
            t.month(),
            t.day(),
            t.hour(),
            t.minute(),
            t.second().min(59),
        )
    };
    let date = ((year - 1980) << 9) | (month << 5) | day;
    let time = (hour << 11) | (min << 5) | (sec / 2);
    (date << 16) | time
}

/// Gegenstück zu [`dos_time`]; `None` bei ungültigem Datum/Uhrzeit.
pub fn from_dos_time(v: u32) -> Option<NaiveDateTime> {
    let date = v >> 16;
    let time = v & 0xffff;
    let d = NaiveDate::from_ymd_opt(1980 + (date >> 9) as i32, (date >> 5) & 0x0f, date & 0x1f)?;
    d.and_hms_opt(time >> 11, (time >> 5) & 0x3f, (time & 0x1f) * 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_pruefwerte() {
        assert_eq!(crc_thp(0, b"123456789"), 48879);
        assert_eq!(crc_thp(0, b""), 0);
        let alle: Vec<u8> = (0..4).flat_map(|_| 0..=255u8).collect();
        assert_eq!(crc_thp(0, &alle), 7949);
        // Stückweise fortschreiben ergibt dasselbe.
        let teil = crc_thp(0, &alle[..300]);
        assert_eq!(crc_thp(teil, &alle[300..]), 7949);
    }

    #[test]
    fn kopf_mit_allen_feldern() {
        let h = BinHeader::parse(r"#BIN#1234#|48879#$5A3B2C1D#C:\tmp\bild.jpg").unwrap();
        assert_eq!(h.len, 1234);
        assert_eq!(h.crc, Some(48879));
        assert_eq!(h.dos_time, Some(0x5A3B_2C1D));
        assert_eq!(h.name, r"C:\tmp\bild.jpg");
    }

    #[test]
    fn kopf_nur_laenge() {
        let h = BinHeader::parse("#BIN#99").unwrap();
        assert_eq!(
            h,
            BinHeader {
                len: 99,
                crc: None,
                dos_time: None,
                name: String::new()
            }
        );
    }

    #[test]
    fn kopf_ungueltig() {
        assert_eq!(BinHeader::parse("#BIN#x"), None);
        assert_eq!(BinHeader::parse("#BIN#"), None);
        assert_eq!(BinHeader::parse("#BIN#12x#name"), None);
        assert_eq!(BinHeader::parse("BIN#12"), None);
        assert_eq!(BinHeader::parse(" #BIN#12"), None);
        assert_eq!(BinHeader::parse("#BIN#99999999999999999999999"), None);
    }

    #[test]
    fn kopf_mit_name_und_beliebiger_reihenfolge() {
        assert_eq!(
            BinHeader::parse("#BIN#5#test.txt").unwrap().name,
            "test.txt"
        );
        let h = BinHeader::parse("#BIN#7#$5A3B2C1D#a.bin#|00042").unwrap();
        assert_eq!(h.crc, Some(42));
        assert_eq!(h.dos_time, Some(0x5A3B_2C1D));
        assert_eq!(h.name, "a.bin");
    }

    #[test]
    fn kopf_mit_raute_im_namen() {
        let h = BinHeader::parse("#BIN#5#|00042#$5A3B2C1D#C#.pdf").unwrap();
        assert_eq!(h.crc, Some(42));
        assert_eq!(h.dos_time, Some(0x5A3B_2C1D));
        assert_eq!(h.name, "C#.pdf");
        for name in [
            "C##.pdf",
            "a#b#c.txt",
            r"C:\a#b\c.txt",
            "Liste#",
            "#report.txt",
            "##x",
            "#",
            "##",
        ] {
            let h = BinHeader::parse(&format!("#BIN#5#|00042#$5A3B2C1D#{name}")).unwrap();
            assert_eq!(h.name, name);
        }
        // Ohne Namen: ein leeres Feld am Ende ist keiner.
        for line in ["#BIN#5#", "#BIN#5#|00042#$5A3B2C1D#", "#BIN#5# "] {
            assert_eq!(BinHeader::parse(line).unwrap().name, "", "{line}");
        }
        // CRC und Zeit nach dem Namen gelten weiter als Felder.
        let h = BinHeader::parse("#BIN#5#C#.pdf#|00042").unwrap();
        assert_eq!((h.name.as_str(), h.crc), ("C#.pdf", Some(42)));
    }

    #[test]
    fn format_und_parse_rundreise() {
        let h = BinHeader {
            len: 4711,
            crc: Some(42),
            dos_time: Some(0x5A3B_2C1D),
            name: "bild.jpg".into(),
        };
        let zeile = h.format();
        assert_eq!(zeile, "#BIN#4711#|00042#$5A3B2C1D#bild.jpg");
        assert_eq!(BinHeader::parse(&zeile), Some(h));
    }

    #[test]
    fn dos_zeit_rundreise() {
        let t = NaiveDate::from_ymd_opt(2026, 11, 25)
            .unwrap()
            .and_hms_opt(23, 59, 58)
            .unwrap();
        let v = dos_time(t);
        assert_eq!(v >> 16, (46 << 9) | (11 << 5) | 25);
        assert_eq!(v & 0xffff, (23 << 11) | (59 << 5) | 29);
        assert_eq!(from_dos_time(v), Some(t));
    }

    #[test]
    fn dos_zeit_ungueltig() {
        assert_eq!(from_dos_time(0), None); // Monat 0
        assert_eq!(from_dos_time(0xffff_ffff), None);
    }
}
