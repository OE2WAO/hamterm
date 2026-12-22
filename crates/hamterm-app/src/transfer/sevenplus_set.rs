//! 7plus-Sammler: legt empfangene Teile im Download-Ordner unter
//! `7plus/<NAME83>-<Größe>-<Teile>/` ab und setzt die Datei zusammen, sobald
//! alle Teile mit allen Zeilen gültig vorliegen. Teile sind Rohbytes (nie
//! als Text umgewandelt); Kopfwerte werden vor jeder Rechnung geprüft.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::files;
use super::sevenplus::{self, DecodedPart, PartHeader, LINE_BYTES};

/// Unterordner im Download-Ordner für noch unvollständige Sätze.
const ROOT_DIR: &str = "7plus";

/// Stand eines 7plus-Satzes nach einem empfangenen Teil (`Event::SevenPlus`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SevenPlusInfo {
    /// 8.3-Name aus dem Kopf (GROSS), leer wenn der Kopf unlesbar ist.
    pub name: String,
    /// Nummer dieses Teils (1-basiert).
    pub part: u16,
    pub parts: u16,
    /// Abgelegte Teile des Satzes (bei Fehlern 0).
    pub have: u16,
    /// Datei zusammengesetzt (`path`).
    pub complete: bool,
    /// Zieldatei (nur bei `complete`).
    pub path: Option<String>,
    /// Hinweis bzw. Fehlergrund (Deutsch).
    pub message: Option<String>,
}

impl SevenPlusInfo {
    /// Fehlerstand zu einem Teil (`have` 0); Name und Nummer aus dem Kopf,
    /// soweit lesbar.
    pub fn error(raw_part: &[u8], message: impl Into<String>) -> SevenPlusInfo {
        let h = sevenplus::decode_part(raw_part).ok().map(|d| d.header);
        SevenPlusInfo {
            name: h.as_ref().map(|h| h.name83.clone()).unwrap_or_default(),
            part: h.as_ref().map_or(0, |h| h.part),
            parts: h.as_ref().map_or(0, |h| h.parts),
            have: 0,
            complete: false,
            path: None,
            message: Some(message.into()),
        }
    }
}

/// Prüft die Kopfwerte, bevor damit gerechnet wird.
fn check_header(h: &PartHeader) -> Result<(), String> {
    if !(1..=sevenplus::MAX_PARTS).contains(&h.parts) {
        return Err(format!("7plus: unzulässige Teilezahl {}", h.parts));
    }
    if !(1..=h.parts).contains(&h.part) {
        return Err(format!("7plus: Teil {} von {} unzulässig", h.part, h.parts));
    }
    if !(1..=sevenplus::MAX_BLOCK_LINES).contains(&h.lines_hex) {
        return Err(format!("7plus: unzulässige Zeilenzahl {}", h.lines_hex));
    }
    if h.size == 0 || h.size > sevenplus::MAX_SIZE {
        return Err(format!("7plus: unzulässige Größe {}", h.size));
    }
    let per_part = u64::from(h.lines_hex) * LINE_BYTES as u64;
    if h.size.div_ceil(per_part) != u64::from(h.parts) {
        return Err(format!(
            "7plus: Kopf widersprüchlich ({} Byte, {} Teile zu {} Zeilen)",
            h.size, h.parts, h.lines_hex
        ));
    }
    Ok(())
}

/// Dekodiert einen Teil und prüft den Kopf.
fn decode_checked(raw: &[u8]) -> Result<DecodedPart, String> {
    let d = sevenplus::decode_part(raw).map_err(|e| format!("7plus: {e}"))?;
    check_header(&d.header)?;
    Ok(d)
}

/// Fehlende bzw. ungültige Zeilen eines Teils (nur Nummern unter der
/// erwarteten Zeilenzahl zählen).
fn missing_lines(d: &DecodedPart) -> u16 {
    let exp = sevenplus::expected_lines(&d.header);
    let good = d.lines.iter().filter(|(n, _)| *n < exp).count();
    exp.saturating_sub(u16::try_from(good).unwrap_or(u16::MAX))
}

pub struct Collector {
    /// `<download>/7plus`: Satzordner.
    root: PathBuf,
    /// `<download>`: fertige Dateien.
    out: PathBuf,
}

impl Collector {
    pub fn new(download_dir: &Path) -> Collector {
        Collector {
            root: download_dir.join(ROOT_DIR),
            out: download_dir.to_path_buf(),
        }
    }

    /// Satzordner zu einem (geprüften) Kopf.
    fn set_dir(&self, h: &PartHeader) -> PathBuf {
        self.root.join(files::safe_name(&format!(
            "{}-{}-{}",
            h.name83, h.size, h.parts
        )))
    }

    /// Dateiname von Teil `part` im Satzordner (`HALLO.7PL`, `MULTI.P01`).
    fn part_name(h: &PartHeader, part: u16) -> String {
        let stem = match h.name83.rfind('.') {
            Some(i) if i > 0 => &h.name83[..i],
            _ => h.name83.as_str(),
        };
        let stem = files::safe_name(stem);
        if h.parts > 1 {
            format!("{stem}.P{part:02X}")
        } else {
            format!("{stem}.7PL")
        }
    }

    /// Abgelegte Teile des Satzes.
    fn stored(&self, h: &PartHeader) -> Vec<u16> {
        let dir = self.set_dir(h);
        (1..=h.parts)
            .filter(|&p| dir.join(Self::part_name(h, p)).is_file())
            .collect()
    }

    fn info(h: &PartHeader, have: usize) -> SevenPlusInfo {
        SevenPlusInfo {
            name: h.name83.clone(),
            part: h.part,
            parts: h.parts,
            have: u16::try_from(have).unwrap_or(u16::MAX),
            complete: false,
            path: None,
            message: None,
        }
    }

    /// Teil ablegen (`<root>/<NAME83>-<size>-<parts>/<NAME>.P01|.7PL`,
    /// überschreibt gleiche Teilnummer), prüft Kopf (`decode_part`), setzt
    /// zusammen, wenn alle Teile da und alle Zeilen gültig: Datei
    /// `<out>/<Name>` über `unique_path` + `.part`/rename, Satzordner löschen.
    pub fn add(&self, raw_part: &[u8]) -> Result<SevenPlusInfo, String> {
        let d = decode_checked(raw_part)?;
        let h = d.header.clone();
        let dir = self.set_dir(&h);
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("7plus: Ordner {} nicht anlegbar: {e}", dir.display()))?;
        let file = dir.join(Self::part_name(&h, h.part));
        std::fs::write(&file, raw_part)
            .map_err(|e| format!("7plus: {} nicht schreibbar: {e}", file.display()))?;
        let have = self.stored(&h);
        let mut info = Self::info(&h, have.len());
        let miss = missing_lines(&d);
        if miss > 0 {
            info.message = Some(format!(
                "Teil {}: {miss} von {} Zeilen fehlerhaft",
                h.part,
                sevenplus::expected_lines(&h)
            ));
        }
        if have.len() < usize::from(h.parts) {
            return Ok(info);
        }
        match self.assemble(&h, &d)? {
            Ok(path) => {
                info.complete = true;
                info.path = Some(path.to_string_lossy().into_owned());
                info.message = None;
                if let Err(e) = std::fs::remove_dir_all(&dir) {
                    info.message = Some(format!("Satzordner nicht gelöscht: {e}"));
                }
            }
            Err(why) => info.message = Some(why),
        }
        Ok(info)
    }

    /// Nur Stand (ohne Ablegen): wie viele Teile des Satzes zu diesem Teil
    /// schon liegen.
    pub fn peek(&self, raw_part: &[u8]) -> Result<SevenPlusInfo, String> {
        let d = decode_checked(raw_part)?;
        let have = self.stored(&d.header);
        Ok(Self::info(&d.header, have.len()))
    }

    /// Alle Teile lesen und prüfen. Äußeres `Err` = Dateifehler, inneres
    /// `Err` = Satz noch nicht verwendbar (Teile bleiben liegen).
    fn assemble(
        &self,
        h: &PartHeader,
        this: &DecodedPart,
    ) -> Result<Result<PathBuf, String>, String> {
        let dir = self.set_dir(h);
        let size = usize::try_from(h.size).map_err(|_| "7plus: Datei zu groß".to_string())?;
        let mut data = vec![0u8; size + LINE_BYTES];
        let mut long_name = None;
        let mut bad = Vec::new();
        for p in 1..=h.parts {
            let d = if p == h.part {
                this.clone()
            } else {
                let f = dir.join(Self::part_name(h, p));
                let raw = std::fs::read(&f)
                    .map_err(|e| format!("7plus: {} nicht lesbar: {e}", f.display()))?;
                match decode_checked(&raw) {
                    Ok(d) => d,
                    Err(e) => return Ok(Err(format!("Teil {p}: {e}"))),
                }
            };
            let dh = &d.header;
            if dh.part != p
                || dh.parts != h.parts
                || dh.size != h.size
                || dh.lines_hex != h.lines_hex
                || dh.name83 != h.name83
            {
                return Ok(Err(format!("Teil {p}: Kopf passt nicht zum Satz")));
            }
            if p == 1 {
                long_name.clone_from(&d.long_name);
            }
            let exp = sevenplus::expected_lines(dh);
            let miss = missing_lines(&d);
            if miss > 0 {
                bad.push(format!("Teil {p}: {miss} von {exp} Zeilen fehlerhaft"));
                continue;
            }
            let base = usize::from(p - 1) * usize::from(h.lines_hex);
            for (no, line) in d.lines.iter().filter(|(n, _)| *n < exp) {
                let off = (base + usize::from(*no)) * LINE_BYTES;
                // Durch `check_header` und `no < exp` innerhalb von `data`.
                if let Some(dst) = data.get_mut(off..off + LINE_BYTES) {
                    dst.copy_from_slice(line);
                }
            }
        }
        if !bad.is_empty() {
            return Ok(Err(bad.join("; ")));
        }
        data.truncate(size);
        let name = files::safe_name(&long_name.unwrap_or_else(|| h.name83.to_lowercase()));
        std::fs::create_dir_all(&self.out)
            .map_err(|e| format!("7plus: Ordner {} nicht anlegbar: {e}", self.out.display()))?;
        let target = files::unique_path(&self.out, &name);
        let mut part = target.as_os_str().to_owned();
        part.push(".part");
        let part = PathBuf::from(part);
        std::fs::write(&part, &data)
            .map_err(|e| format!("7plus: {} nicht schreibbar: {e}", part.display()))?;
        if let Err(e) = std::fs::rename(&part, &target) {
            let _ = std::fs::remove_file(&part);
            return Err(format!("7plus: {} nicht anlegbar: {e}", target.display()));
        }
        Ok(Ok(target))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transfer::sevenplus::{encode, special_line, EncodeOpts};

    const HALLO: &[u8] = include_bytes!("../../tests/fixtures/7plus/hallo.7pl");
    const BYTE256: &[u8] = include_bytes!("../../tests/fixtures/7plus/byte256.7pl");
    const MULTI1: &[u8] = include_bytes!("../../tests/fixtures/7plus/multi.p01");
    const MULTI2: &[u8] = include_bytes!("../../tests/fixtures/7plus/multi.p02");

    fn set_dirs(dl: &Path) -> Vec<String> {
        match std::fs::read_dir(dl.join(ROOT_DIR)) {
            Ok(r) => r
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect(),
            Err(_) => Vec::new(),
        }
    }

    #[test]
    fn add_single_part_assembles() {
        let t = tempfile::tempdir().unwrap();
        let c = Collector::new(t.path());
        let i = c.add(HALLO).unwrap();
        assert!(i.complete, "{i:?}");
        assert_eq!((i.part, i.parts, i.have), (1, 1, 1));
        assert_eq!(i.name, "HALLO.TXT");
        let p = t.path().join("hallo.txt");
        assert_eq!(i.path.as_deref(), Some(p.to_string_lossy().as_ref()));
        assert_eq!(std::fs::read(&p).unwrap(), b"Hallo\n");
        assert!(set_dirs(t.path()).is_empty(), "Satzordner weg");
    }

    #[test]
    fn add_multi_in_reverse_order() {
        let t = tempfile::tempdir().unwrap();
        let c = Collector::new(t.path());
        let i = c.add(MULTI2).unwrap();
        assert_eq!((i.part, i.parts, i.have, i.complete), (2, 2, 1, false));
        assert_eq!(i.message, None);
        assert_eq!(set_dirs(t.path()), vec!["MULTI.BIN-200-2".to_string()]);
        let set = t.path().join(ROOT_DIR).join("MULTI.BIN-200-2");
        assert!(set.join("MULTI.P02").is_file());
        let i = c.add(MULTI1).unwrap();
        assert_eq!((i.part, i.have, i.complete), (1, 2, true));
        let p = PathBuf::from(i.path.unwrap());
        assert_eq!(p, t.path().join("multi.bin"));
        assert_eq!(std::fs::read(p).unwrap(), (0..200).collect::<Vec<u8>>());
        assert!(!set.exists());
    }

    #[test]
    fn duplicate_part_idempotent() {
        let t = tempfile::tempdir().unwrap();
        let c = Collector::new(t.path());
        let a = c.add(MULTI1).unwrap();
        let b = c.add(MULTI1).unwrap();
        assert_eq!(a, b);
        assert_eq!(b.have, 1);
        let set = t.path().join(ROOT_DIR).join("MULTI.BIN-200-2");
        assert_eq!(std::fs::read_dir(&set).unwrap().count(), 1);
    }

    #[test]
    fn bad_line_keeps_parts() {
        let t = tempfile::tempdir().unwrap();
        let c = Collector::new(t.path());
        let mut raw = BYTE256.to_vec();
        // Erste Datenzeile (nach Start- und Langnamenzeile) verfälschen.
        let i = 2 * 70 + 5;
        raw[i] = if raw[i] == 0x22 { 0x23 } else { 0x22 };
        let info = c.add(&raw).unwrap();
        assert!(!info.complete);
        assert_eq!(info.have, 1);
        let msg = info.message.unwrap();
        assert!(msg.contains("Teil 1") && msg.contains("1 von 5"), "{msg}");
        let set = t.path().join(ROOT_DIR).join("BYTE256.BIN-256-1");
        assert!(set.join("BYTE256.7PL").is_file(), "Teil bleibt");
        assert!(!t.path().join("byte256.bin").exists());
        // Richtige Fassung desselben Teils ersetzt die verfälschte.
        let info = c.add(BYTE256).unwrap();
        assert!(info.complete, "{info:?}");
        assert_eq!(
            std::fs::read(t.path().join("byte256.bin")).unwrap(),
            (0..=255).collect::<Vec<u8>>()
        );
    }

    #[test]
    fn mixed_sets_separate() {
        let t = tempfile::tempdir().unwrap();
        let c = Collector::new(t.path());
        // Gleicher Name, andere Größe und Teilezahl: eigener Satz.
        let data: Vec<u8> = (0..300u16).map(|v| v as u8).collect();
        let o = EncodeOpts {
            block_lines: 2,
            extended: false,
        };
        let other = encode(&data, "multi.bin", 0, &o).unwrap();
        assert_eq!(other.len(), 3);
        assert_eq!(c.add(MULTI1).unwrap().have, 1);
        let i = c.add(&other[1].bytes).unwrap();
        assert_eq!((i.have, i.parts), (1, 3));
        let mut d = set_dirs(t.path());
        d.sort();
        assert_eq!(d, vec!["MULTI.BIN-200-2", "MULTI.BIN-300-3"]);
        assert!(c.add(MULTI2).unwrap().complete);
        assert_eq!(set_dirs(t.path()), vec!["MULTI.BIN-300-3".to_string()]);
    }

    #[test]
    fn existing_target_gets_suffix() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("hallo.txt"), b"alt").unwrap();
        let c = Collector::new(t.path());
        let i = c.add(HALLO).unwrap();
        let p = t.path().join("hallo (2).txt");
        assert_eq!(i.path.as_deref(), Some(p.to_string_lossy().as_ref()));
        assert_eq!(std::fs::read(p).unwrap(), b"Hallo\n");
        assert_eq!(std::fs::read(t.path().join("hallo.txt")).unwrap(), b"alt");
    }

    #[test]
    fn long_name_dangerous_is_sanitized() {
        let t = tempfile::tempdir().unwrap();
        let dl = t.path().join("a").join("b");
        let enc = encode(b"boese", "..\\..\\x", 0, &EncodeOpts::default()).unwrap();
        let d = sevenplus::decode_part(&enc[0].bytes).unwrap();
        assert_eq!(d.long_name.as_deref(), Some("..\\..\\x"));
        let i = Collector::new(&dl).add(&enc[0].bytes).unwrap();
        assert!(i.complete);
        let p = PathBuf::from(i.path.unwrap());
        assert_eq!(p, dl.join("x"));
        assert_eq!(std::fs::read(&p).unwrap(), b"boese");
        assert!(!t.path().join("x").exists());
    }

    #[test]
    fn peek_counts_without_writing() {
        let t = tempfile::tempdir().unwrap();
        let c = Collector::new(t.path());
        let i = c.peek(MULTI1).unwrap();
        assert_eq!((i.part, i.parts, i.have, i.complete), (1, 2, 0, false));
        assert!(!t.path().join(ROOT_DIR).exists(), "nichts angelegt");
        c.add(MULTI1).unwrap();
        let i = c.peek(MULTI2).unwrap();
        assert_eq!((i.part, i.have), (2, 1));
        let set = t.path().join(ROOT_DIR).join("MULTI.BIN-200-2");
        assert!(!set.join("MULTI.P02").exists());
    }

    /// HALLO mit anderer Startzeile (gültige Mini-CRC über den neuen Kopf).
    fn with_header(head: &str) -> Vec<u8> {
        let mut h = head.as_bytes().to_vec();
        assert_eq!(h.len(), 62, "{head}");
        h.extend_from_slice(&[0xB0, 0xB1, 0xB2, b'*']);
        let mut raw = special_line(h);
        raw.push(b'\n');
        let first = HALLO.iter().position(|&c| c == b'\n').unwrap();
        raw.extend_from_slice(&HALLO[first + 1..]);
        raw
    }

    #[test]
    fn crafted_header_values_rejected() {
        let t = tempfile::tempdir().unwrap();
        let c = Collector::new(t.path());
        // Kontrolle: unverändert gültig.
        let ok = with_header(" go_7+. 001 of 001 HALLO.TXT    0000006 0040 001 (7PLUS v2.2) ");
        assert_eq!(ok, HALLO);
        for head in [
            " go_7+. 000 of 001 HALLO.TXT    0000006 0040 001 (7PLUS v2.2) ",
            " go_7+. 003 of 002 HALLO.TXT    0000006 0040 001 (7PLUS v2.2) ",
            " go_7+. 001 of 000 HALLO.TXT    0000006 0040 001 (7PLUS v2.2) ",
            " go_7+. 001 of 300 HALLO.TXT    0000006 0040 001 (7PLUS v2.2) ",
            " go_7+. 001 of 001 HALLO.TXT    0000006 0040 000 (7PLUS v2.2) ",
            " go_7+. 001 of 001 HALLO.TXT    0000006 0040 FFF (7PLUS v2.2) ",
            " go_7+. 001 of 001 HALLO.TXT    0000000 0040 001 (7PLUS v2.2) ",
            " go_7+. 001 of 001 HALLO.TXT    9999999 0040 001 (7PLUS v2.2) ",
            // 200 Byte passen nicht in 1 Teil zu 1 Zeile.
            " go_7+. 001 of 001 HALLO.TXT    0000200 0040 001 (7PLUS v2.2) ",
        ] {
            let raw = with_header(head);
            assert!(c.add(&raw).is_err(), "{head}");
            assert!(c.peek(&raw).is_err(), "{head}");
        }
        assert!(!t.path().join(ROOT_DIR).exists());
    }

    #[test]
    fn line_number_beyond_expected_is_ignored() {
        let t = tempfile::tempdir().unwrap();
        let c = Collector::new(t.path());
        // BYTE256 (5 Zeilen) unter einem Kopf mit nur 62 Byte: Zeilen 1..4
        // liegen jenseits der erwarteten einen Zeile und werden übergangen.
        let mut raw = Vec::new();
        let mut h = b" go_7+. 001 of 001 BYTE256.BIN  0000062 0040 001 (7PLUS v2.2) ".to_vec();
        h.extend_from_slice(&[0xB0, 0xB1, 0xB2, b'*']);
        raw.extend_from_slice(&special_line(h));
        raw.push(b'\n');
        let first = BYTE256.iter().position(|&c| c == b'\n').unwrap();
        raw.extend_from_slice(&BYTE256[first + 1..]);
        let i = c.add(&raw).unwrap();
        assert!(i.complete, "{i:?}");
        let p = PathBuf::from(i.path.unwrap());
        assert_eq!(std::fs::read(p).unwrap(), (0..62).collect::<Vec<u8>>());
    }

    #[test]
    fn info_json_shape() {
        let i = SevenPlusInfo {
            name: "HALLO.TXT".into(),
            part: 1,
            parts: 2,
            have: 1,
            complete: false,
            path: None,
            message: None,
        };
        assert_eq!(
            serde_json::to_string(&i).unwrap(),
            r#"{"name":"HALLO.TXT","part":1,"parts":2,"have":1,"complete":false,"path":null,"message":null}"#
        );
        let e = SevenPlusInfo::error(MULTI2, "kaputt");
        assert_eq!(
            (e.name.as_str(), e.part, e.parts, e.have),
            ("MULTI.BIN", 2, 2, 0)
        );
        assert_eq!(e.message.as_deref(), Some("kaputt"));
        let e = SevenPlusInfo::error(b"x", "kaputt");
        assert_eq!((e.name.as_str(), e.part), ("", 0));
    }
}
