//! Dateinamen und Dateien für AutoBIN: sichere Namen von der Gegenstelle,
//! freie Zielpfade, Download-Ordner und ZIP vor dem Senden.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

/// Höchstlänge eines gespeicherten Namens (Zeichen).
const MAX_NAME: usize = 120;
/// Ersatzname, wenn vom Namen nichts übrig bleibt.
const FALLBACK: &str = "autobin.bin";

/// Windows-Gerätenamen, die auch mit Endung nicht als Datei gehen.
const DEVICES: [&str; 4] = ["CON", "PRN", "AUX", "NUL"];

/// Schon gepackte Formate, bei denen ZIP nichts bringt (Spec 2.9).
const PACKED: [&str; 17] = [
    "zip", "7z", "rar", "gz", "bz2", "xz", "jpg", "jpeg", "png", "gif", "mp3", "ogg", "pdf",
    "docx", "xlsx", "pptx", "odt",
];

/// Macht aus einem Namen der Gegenstelle einen sicheren Dateinamen ohne
/// Pfad: nur der Teil nach dem letzten `/` bzw. `\`, Steuerzeichen und
/// `<>:"|?*` werden `_`, Windows-Gerätenamen bekommen `_` davor, Punkte und
/// Leerzeichen am Rand fallen weg, `.part`/`.part.json` am Ende bekommt `_`
/// dahinter, höchstens 120 Zeichen (Endung bleibt).
/// Bleibt nichts übrig: `autobin.bin`.
pub fn safe_name(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let mut name = trim_edges(&cleaned).to_string();
    if name.is_empty() {
        return FALLBACK.to_string();
    }
    if is_device_name(&name) {
        name.insert(0, '_');
    }
    if name.chars().count() > MAX_NAME {
        name = shorten(&name);
    }
    // Erst nach dem Kürzen prüfen: Die Kürzung kann auf `.part` enden.
    if is_part_name(&name) {
        // Teildateien legt nur hamterm selbst an (sonst könnte die
        // Gegenstelle eine fortsetzbare Teildatei unterschieben).
        name.push('_');
        if name.chars().count() > MAX_NAME {
            // Endung `.part_`/`.json_` bleibt beim Kürzen erhalten.
            name = shorten(&name);
        }
    }
    if name.is_empty() {
        FALLBACK.to_string()
    } else {
        name
    }
}

/// Endet auf `.part` bzw. `.part.json` (Groß/klein egal).
fn is_part_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.ends_with(".part") || n.ends_with(".part.json")
}

fn trim_edges(s: &str) -> &str {
    s.trim_matches(|c| c == '.' || c == ' ')
}

fn is_device_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    if DEVICES.contains(&stem.as_str()) {
        return true;
    }
    let b = stem.as_bytes();
    b.len() == 4
        && (stem.starts_with("COM") || stem.starts_with("LPT"))
        && (b'1'..=b'9').contains(&b[3])
}

/// Kürzt auf `MAX_NAME` Zeichen und behält eine kurze Endung.
fn shorten(name: &str) -> String {
    let ext = match name.rfind('.') {
        Some(i) if i > 0 && name[i..].chars().count() <= 20 => &name[i..],
        _ => "",
    };
    let stem = &name[..name.len() - ext.len()];
    let keep = MAX_NAME - ext.chars().count();
    let stem: String = stem.chars().take(keep).collect();
    let stem = trim_edges(&stem);
    if stem.is_empty() {
        return String::new();
    }
    format!("{stem}{ext}")
}

/// Kürzt `name` auf höchstens `max_bytes` Bytes (UTF-8) und behält eine
/// kurze Endung, solange vom Stamm mindestens 8 Bytes bleiben. Gekürzt wird
/// nur an Zeichengrenzen.
pub fn fit_name(name: &str, max_bytes: usize) -> String {
    if name.len() <= max_bytes {
        return name.to_string();
    }
    let ext = match name.rfind('.') {
        Some(i) if i > 0 && name.len() - i <= 16 && max_bytes >= name.len() - i + 8 => &name[i..],
        _ => "",
    };
    let stem = &name[..name.len() - ext.len()];
    let room = max_bytes - ext.len();
    let mut end = 0;
    for (i, c) in stem.char_indices() {
        if i + c.len_utf8() > room {
            break;
        }
        end = i + c.len_utf8();
    }
    let stem = trim_edges(&stem[..end]);
    if stem.is_empty() {
        // Nichts Sinnvolles übrig (sehr kleines Budget): Ersatzname gekürzt.
        return FALLBACK.chars().take(max_bytes).collect();
    }
    format!("{stem}{ext}")
}

/// Freier Pfad für `name` in `dir`: vorhandene Dateien und laufende
/// Empfänge (`<x>.part`) werden nicht überschrieben, sondern
/// `name (2).ext`, `name (3).ext` … gewählt.
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let taken = |p: &Path| {
        let mut part = p.as_os_str().to_owned();
        part.push(".part");
        p.exists() || Path::new(&part).exists()
    };
    let first = dir.join(name);
    if !taken(&first) {
        return first;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    let mut n = 2u64;
    loop {
        let p = dir.join(format!("{stem} ({n}){ext}"));
        if !taken(&p) {
            return p;
        }
        n += 1;
    }
}

/// Standard-Download-Ordner: `<Downloads>/hamterm`, ersatzweise
/// `<Home>/hamterm` bzw. `<Temp>/hamterm`.
pub fn default_download_dir() -> PathBuf {
    let base = directories::UserDirs::new()
        .and_then(|u| {
            u.download_dir()
                .map(Path::to_path_buf)
                .or_else(|| Some(u.home_dir().to_path_buf()))
        })
        .unwrap_or_else(std::env::temp_dir);
    base.join("hamterm")
}

/// Packt `src` (Deflate, ein Eintrag mit dem Dateinamen) nach
/// `<tmp_dir>/<name>.zip`; legt `tmp_dir` bei Bedarf an.
pub fn zip_file(src: &Path, tmp_dir: &Path) -> Result<PathBuf, String> {
    let name = src
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| format!("Kein Dateiname: {}", src.display()))?;
    let mut input = std::fs::File::open(src)
        .map_err(|e| format!("Datei {} nicht lesbar: {e}", src.display()))?;
    std::fs::create_dir_all(tmp_dir)
        .map_err(|e| format!("Ordner {} nicht anlegbar: {e}", tmp_dir.display()))?;
    let out_path = tmp_dir.join(format!("{name}.zip"));
    let zip_err =
        |e: &dyn std::fmt::Display| format!("ZIP {} fehlgeschlagen: {e}", out_path.display());
    let out = std::fs::File::create(&out_path).map_err(|e| zip_err(&e))?;
    let mut w = zip::ZipWriter::new(out);
    // Ohne ZIP64 (`large_file`): ältere Entpacker lesen es nicht, und
    // gesendet werden höchstens 10 MB.
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let result = (|| {
        w.start_file(name.as_str(), opts).map_err(|e| zip_err(&e))?;
        std::io::copy(&mut input, &mut w).map_err(|e| zip_err(&e))?;
        w.finish().map_err(|e| zip_err(&e))?;
        Ok(())
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_file(&out_path);
        return Err(e);
    }
    Ok(out_path)
}

/// Begleitdaten einer Teildatei (`<Ziel>.part.json`) für das Fortsetzen
/// (DIDADIT, YAPP, hamterm): Verfahren, angekündigte Größe, MD5 (Hex,
/// klein; YAPP und hamterm ohne). Nur hamterm (ab Version 2): SHA-256 der
/// Datei, Größe und Kennung des Stroms (Hex, klein), Strom gepackt. Die
/// Zusatzfelder fehlen in älteren Begleitdateien (`None`) und werden ohne
/// Wert nicht geschrieben.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq, Debug)]
pub struct PartMeta {
    pub protocol: String,
    pub size: u64,
    pub md5: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_tag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deflate: Option<bool>,
}

/// Pfad der Begleitdatei: `<part>.json`.
fn meta_path(part: &Path) -> PathBuf {
    let mut p = part.as_os_str().to_owned();
    p.push(".json");
    PathBuf::from(p)
}

/// Schreibt die Begleitdatei zur Teildatei `part`.
pub fn write_meta(part: &Path, m: &PartMeta) -> std::io::Result<()> {
    let json = serde_json::to_vec(m).map_err(std::io::Error::other)?;
    std::fs::write(meta_path(part), json)
}

/// Liest die Begleitdatei zur Teildatei `part` (`None`: fehlt/unlesbar).
pub fn read_meta(part: &Path) -> Option<PartMeta> {
    let data = std::fs::read(meta_path(part)).ok()?;
    serde_json::from_slice(&data).ok()
}

/// Teildateien, die gerade ein Empfang (irgendeiner Sitzung) offen hat.
/// Solche werden von `find_resume` übergangen, damit nie zwei Empfänge an
/// dieselbe Teildatei anhängen.
#[derive(Clone, Default, Debug)]
pub struct OpenParts(Arc<Mutex<HashSet<PathBuf>>>);

impl OpenParts {
    fn set(&self) -> std::sync::MutexGuard<'_, HashSet<PathBuf>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `part` ist gerade offen.
    pub fn is_open(&self, part: &Path) -> bool {
        self.set().contains(part)
    }

    /// Belegt `part`, bis der Beleg fallen gelassen wird.
    pub fn claim(&self, part: &Path) -> PartClaim {
        self.set().insert(part.to_path_buf());
        PartClaim {
            parts: self.clone(),
            path: part.to_path_buf(),
        }
    }
}

/// Beleg einer offenen Teildatei (gibt sie beim Fallenlassen frei).
#[derive(Debug)]
pub struct PartClaim {
    parts: OpenParts,
    path: PathBuf,
}

impl Drop for PartClaim {
    fn drop(&mut self) {
        self.parts.set().remove(&self.path);
    }
}

/// `file` ist `name` oder eine Ausweichform `stem (n)ext` von `unique_path`.
fn is_name_or_numbered(file: &str, name: &str) -> bool {
    if file == name {
        return true;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    file.strip_prefix(stem)
        .and_then(|r| r.strip_prefix(" ("))
        .and_then(|r| r.strip_suffix(ext))
        .and_then(|r| r.strip_suffix(')'))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Sucht in `dir` eine fortsetzbare Teildatei zu `name` (oder `name (n)`):
/// Begleitdatei mit gleichem Verfahren, gleicher Größe und gleicher MD5
/// (Groß/klein egal; beide ohne MD5 gilt als gleich), vorhandene Bytes
/// `0 < have <= size`; gerade offene Teildateien (`open`) zählen nicht.
/// Liefert (Teildatei, vorhandene Bytes); bei mehreren Treffern die mit dem
/// kleinsten Namen.
pub fn find_resume(
    dir: &Path,
    name: &str,
    protocol: &str,
    size: u64,
    md5: Option<&str>,
    open: &OpenParts,
) -> Option<(PathBuf, u64)> {
    let md5_eq = |m: Option<&str>| match (m, md5) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        (None, None) => true,
        _ => false,
    };
    let mut hits: Vec<(PathBuf, u64)> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|e| {
            let file = e.file_name().to_str()?.to_string();
            let target = file.strip_suffix(".part")?;
            if !is_name_or_numbered(target, name) {
                return None;
            }
            let part = e.path();
            if open.is_open(&part) {
                return None;
            }
            let meta = read_meta(&part)?;
            if meta.protocol != protocol || meta.size != size || !md5_eq(meta.md5.as_deref()) {
                return None;
            }
            let have = std::fs::metadata(&part).ok().filter(|m| m.is_file())?.len();
            (have > 0 && have <= size).then_some((part, have))
        })
        .collect();
    hits.sort();
    hits.into_iter().next()
}

/// Sucht in `dir` eine fortsetzbare Teildatei des Verfahrens `protocol`
/// unabhängig vom Namen: Begleitdatei mit gleicher Größe, SHA-256 der Datei,
/// Stromgröße und Strom-Kennung (Hex, Groß/klein egal), vorhandene Bytes
/// `0 < have < stream_size`; gerade offene Teildateien (`open`) zählen
/// nicht. Liefert (Teildatei, vorhandene Bytes); bei mehreren Treffern die
/// mit dem kleinsten Namen.
pub fn find_resume_by_hash(
    dir: &Path,
    protocol: &str,
    size: u64,
    sha256_hex: &str,
    stream_size: u64,
    tag_hex: &str,
    open: &OpenParts,
) -> Option<(PathBuf, u64)> {
    let eq =
        |m: &Option<String>, want: &str| m.as_deref().is_some_and(|v| v.eq_ignore_ascii_case(want));
    let mut hits: Vec<(PathBuf, u64)> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|e| {
            e.file_name().to_str()?.strip_suffix(".part")?;
            let part = e.path();
            if open.is_open(&part) {
                return None;
            }
            let meta = read_meta(&part)?;
            if meta.protocol != protocol
                || meta.size != size
                || meta.stream_size != Some(stream_size)
                || !eq(&meta.sha256, sha256_hex)
                || !eq(&meta.stream_tag, tag_hex)
            {
                return None;
            }
            let have = std::fs::metadata(&part).ok().filter(|m| m.is_file())?.len();
            (have > 0 && have < stream_size).then_some((part, have))
        })
        .collect();
    hits.sort();
    hits.into_iter().next()
}

/// Löscht in `dir` Teildateien (`<x>.part` samt `<x>.part.json`) des
/// Verfahrens `protocol`, deren Begleitdatei älter als `max_age` ist
/// (Änderungszeit). Andere Verfahren und Teildateien ohne lesbare
/// Begleitdatei bleiben. Liefert die Zahl der gelöschten Teildateien.
pub fn sweep_parts(dir: &Path, protocol: &str, max_age: std::time::Duration) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let now = std::time::SystemTime::now();
    let mut n = 0;
    for e in entries.filter_map(Result::ok) {
        if !e.file_name().to_str().is_some_and(|f| f.ends_with(".part")) {
            continue;
        }
        let part = e.path();
        if !std::fs::metadata(&part).is_ok_and(|m| m.is_file()) {
            continue;
        }
        if read_meta(&part).is_none_or(|m| m.protocol != protocol) {
            continue;
        }
        let meta = meta_path(&part);
        let old = std::fs::metadata(&meta)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| now.duration_since(t).ok())
            .is_some_and(|age| age > max_age);
        if old && std::fs::remove_file(&part).is_ok() {
            let _ = std::fs::remove_file(&meta);
            n += 1;
        }
    }
    n
}

/// Liegt `target` direkt in `dir` (Elternordner kanonisch gleich) und ist
/// sein Name sicher (`safe_name`)? Liefert `dir` + Name, sonst Fehler.
pub fn in_download_dir(dir: &Path, target: &Path) -> Result<PathBuf, String> {
    let outside = || format!("{} liegt nicht im Download-Ordner", target.display());
    let name = target.file_name().ok_or_else(outside)?;
    if Path::new(name) != Path::new(&safe_name(&name.to_string_lossy())) {
        return Err(outside());
    }
    let parent = target.parent().ok_or_else(outside)?;
    let same = match (parent.canonicalize(), dir.canonicalize()) {
        (Ok(p), Ok(d)) => p == d,
        _ => false,
    };
    if !same {
        return Err(outside());
    }
    Ok(dir.join(name))
}

/// Löscht `<target>.part` und `<target>.part.json` (fehlende sind kein
/// Fehler). Fehler, wenn `target` nicht direkt in `dir` liegt.
pub fn discard_partial(dir: &Path, target: &Path) -> Result<(), String> {
    let mut part = in_download_dir(dir, target)?.into_os_string();
    part.push(".part");
    let part = PathBuf::from(part);
    for p in [meta_path(&part), part] {
        match std::fs::remove_file(&p) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{} nicht löschbar: {e}", p.display())),
        }
    }
    Ok(())
}

/// Schlägt ZIP vor, außer bei schon gepackten Formaten (Endung, Groß/klein egal).
pub fn suggest_zip(name: &str) -> bool {
    let ext = match name.rfind('.') {
        Some(i) => name[i + 1..].to_ascii_lowercase(),
        None => return true,
    };
    !PACKED.contains(&ext.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn safe_name_faelle_aus_review() {
        assert_eq!(safe_name(r"..\..\x"), "x");
        assert_eq!(safe_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_name(r"C:\Windows\x"), "x");
        assert_eq!(safe_name("C:x"), "C_x");
        assert_eq!(safe_name("con.txt"), "_con.txt");
        assert_eq!(safe_name("CON"), "_CON");
        assert_eq!(safe_name("Lpt9.tar.gz"), "_Lpt9.tar.gz");
        assert_eq!(safe_name("com10.txt"), "com10.txt");
        assert_eq!(safe_name("console.txt"), "console.txt");
        assert_eq!(safe_name(""), "autobin.bin");
        assert_eq!(safe_name(".."), "autobin.bin");
        assert_eq!(safe_name(r"dir\"), "autobin.bin");
        assert_eq!(safe_name("  . bild.jpg . "), "bild.jpg");
        assert_eq!(
            safe_name("a<b>c:d\"e|f?g*h\u{1}i\u{7f}.txt"),
            "a_b_c_d_e_f_g_h_i_.txt"
        );
        assert_eq!(safe_name("Bild äöü.jpg"), "Bild äöü.jpg");
    }

    #[test]
    fn safe_name_neutralises_part_suffix() {
        // Die Gegenstelle darf keine Teildatei samt Begleitdatei anlegen.
        assert_eq!(safe_name("x.bin.part"), "x.bin.part_");
        assert_eq!(safe_name("x.bin.part.json"), "x.bin.part.json_");
        assert_eq!(safe_name("X.BIN.PART"), "X.BIN.PART_");
        assert_eq!(safe_name("x.bin.Part.JSON"), "x.bin.Part.JSON_");
        assert_eq!(safe_name(r"..\x.part. "), "x.part_");
        assert_eq!(safe_name(".part"), "part");
        // Nur am Ende.
        assert_eq!(safe_name("x.part.txt"), "x.part.txt");
        assert_eq!(safe_name("x.json"), "x.json");
        assert_eq!(safe_name("xpart"), "xpart");
        // Lange Namen: höchstens 120 Zeichen, Endung neutralisiert.
        let lang = format!("{}.part", "y".repeat(300));
        let s = safe_name(&lang);
        assert_eq!(s.chars().count(), 120);
        assert!(s.ends_with(".part_"), "{s}");
        for raw in ["a.part", "a.part.json", "b.PART.Json", &lang] {
            let n = safe_name(raw).to_ascii_lowercase();
            assert!(
                !n.ends_with(".part") && !n.ends_with(".part.json"),
                "{raw:?}"
            );
        }
    }

    #[test]
    fn safe_name_shortening_never_yields_part_suffix() {
        // Lange Endung (> 20 Zeichen) fällt beim Kürzen weg; die Kürzung
        // auf 120 Zeichen endet dann genau auf `.part` bzw. `.part.json`.
        let tail = format!(".{}", "b".repeat(25));
        let cases = [
            (format!("{}.part{tail}", "a".repeat(115)), ".part_"),
            (
                format!("{}.part.json{tail}", "a".repeat(109)),
                ".part.json_",
            ),
            // 121 Zeichen nach dem `_`: erneut gekürzt, Endung `.json_` bleibt.
            (format!("{}.part.json{tail}", "a".repeat(110)), ".par.json_"),
            (format!("{}.PART{tail}", "a".repeat(115)), ".PART_"),
        ];
        for (raw, suffix) in &cases {
            let n = safe_name(raw);
            assert!(n.chars().count() <= 120, "{n}");
            let low = n.to_ascii_lowercase();
            assert!(
                !low.ends_with(".part") && !low.ends_with(".part.json"),
                "{raw:?} -> {n:?}"
            );
            assert!(n.ends_with(suffix), "{n}");
        }
        // Beliebige Längen rund um die Grenze.
        for len in 100..130 {
            for mid in [".part", ".part.json", ".Part.Json"] {
                let raw = format!("{}{mid}{tail}", "c".repeat(len));
                let low = safe_name(&raw).to_ascii_lowercase();
                assert!(low.chars().count() <= 120, "{raw:?}");
                assert!(
                    !low.ends_with(".part") && !low.ends_with(".part.json"),
                    "{raw:?} -> {low:?}"
                );
            }
        }
    }

    #[test]
    fn find_resume_ignores_planted_peer_names() {
        // Gegenstelle schickt `x.bin.part` und `x.bin.part.json` als Dateien:
        // Nach `safe_name` landen sie unter neutralisierten Namen, ein
        // späterer Empfang von `x.bin` setzt nichts davon fort.
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        let json = br#"{"protocol":"yapp","size":10,"md5":null}"#;
        std::fs::write(d.join(safe_name("x.bin.part")), b"BOESE").unwrap();
        std::fs::write(d.join(safe_name("x.bin.part.json")), json).unwrap();
        assert_eq!(
            find_resume(d, "x.bin", "yapp", 10, None, &OpenParts::default()),
            None
        );
        // Teildatei, die kein reguläres File ist (Ordner): ignorieren.
        std::fs::create_dir(d.join("y.bin.part")).unwrap();
        std::fs::write(d.join("y.bin.part.json"), json).unwrap();
        assert_eq!(
            find_resume(d, "y.bin", "yapp", 10, None, &OpenParts::default()),
            None
        );
    }

    #[test]
    fn safe_name_sehr_lang_behaelt_endung() {
        let lang = format!("{}.jpg", "ä".repeat(500));
        let s = safe_name(&lang);
        assert_eq!(s.chars().count(), 120);
        assert!(s.ends_with(".jpg"));
        let ohne = "x".repeat(300);
        assert_eq!(safe_name(&ohne), "x".repeat(120));
    }

    #[test]
    fn fit_name_kuerzt_auf_bytes_und_behaelt_endung() {
        assert_eq!(fit_name("kurz.txt", 40), "kurz.txt");
        let lang = format!("{}.zip", "a".repeat(100));
        let f = fit_name(&lang, 40);
        assert_eq!(f.len(), 40);
        assert!(f.ends_with(".zip"));
        // Umlaute: nie mitten im Zeichen, Bytes zählen.
        let u = format!("{}.txt", "ä".repeat(50));
        let f = fit_name(&u, 41);
        assert!(f.len() <= 41, "{f}");
        assert!(f.ends_with(".txt"));
        // Endung zu lang für das Budget: nur gekürzt.
        let f = fit_name(&format!("{}.abcdefghij", "x".repeat(30)), 12);
        assert_eq!(f, "x".repeat(12));
        // Rand-Punkte fallen weg.
        assert_eq!(fit_name("ab . . . . . . . . .txt", 12), "ab.txt");
    }

    #[test]
    fn safe_name_bleibt_im_ordner() {
        let dir = Path::new("downloads");
        for raw in [
            r"..\..\x",
            r"C:\Windows\x",
            "/etc/x",
            "..",
            "a/../../b",
            r"\\server\share\x",
        ] {
            let n = safe_name(raw);
            let p = dir.join(&n);
            assert_eq!(p.parent(), Some(dir), "{raw:?} -> {n:?}");
            assert!(!n.contains(['/', '\\', ':']), "{raw:?} -> {n:?}");
            assert_ne!(n, "..");
        }
    }

    #[test]
    fn unique_path_zaehlt_hoch() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        assert_eq!(unique_path(d, "bild.jpg"), d.join("bild.jpg"));
        std::fs::write(d.join("bild.jpg"), b"1").unwrap();
        assert_eq!(unique_path(d, "bild.jpg"), d.join("bild (2).jpg"));
        std::fs::write(d.join("bild (2).jpg.part"), b"1").unwrap();
        assert_eq!(unique_path(d, "bild.jpg"), d.join("bild (3).jpg"));
        // Nur ein .part vorhanden zählt auch als belegt.
        std::fs::write(d.join("liesmich.part"), b"1").unwrap();
        assert_eq!(unique_path(d, "liesmich"), d.join("liesmich (2)"));
    }

    #[test]
    fn download_ordner_endet_mit_hamterm() {
        assert!(default_download_dir().ends_with("hamterm"));
    }

    #[test]
    fn zip_rundreise() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("notiz.txt");
        let inhalt: Vec<u8> = b"73 de OE2WAO\r\n".repeat(200);
        std::fs::write(&src, &inhalt).unwrap();
        let ziel = tmp.path().join("hamterm-tx");
        let zip = zip_file(&src, &ziel).unwrap();
        assert_eq!(zip, ziel.join("notiz.txt.zip"));
        let f = std::fs::File::open(&zip).unwrap();
        let mut ar = zip::ZipArchive::new(f).unwrap();
        assert_eq!(ar.len(), 1);
        let mut e = ar.by_index(0).unwrap();
        assert_eq!(e.name(), "notiz.txt");
        assert_eq!(e.compression(), zip::CompressionMethod::Deflated);
        let mut gelesen = Vec::new();
        e.read_to_end(&mut gelesen).unwrap();
        assert_eq!(gelesen, inhalt);
    }

    #[test]
    fn zip_fehlende_datei_ist_fehler() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(zip_file(&tmp.path().join("fehlt.txt"), tmp.path()).is_err());
    }

    fn meta(protocol: &str, size: u64, md5: Option<&str>) -> PartMeta {
        PartMeta {
            protocol: protocol.into(),
            size,
            md5: md5.map(str::to_string),
            ..PartMeta::default()
        }
    }

    fn hm_meta(size: u64, sha: &str, stream_size: u64, tag: &str) -> PartMeta {
        PartMeta {
            protocol: "hamterm".into(),
            size,
            md5: None,
            sha256: Some(sha.into()),
            stream_size: Some(stream_size),
            stream_tag: Some(tag.into()),
            deflate: Some(true),
        }
    }

    #[test]
    fn part_meta_old_files_stay_readable() {
        let tmp = tempfile::tempdir().unwrap();
        let part = tmp.path().join("a.bin.part");
        std::fs::write(
            tmp.path().join("a.bin.part.json"),
            br#"{"protocol":"didadit","size":5,"md5":"ab"}"#,
        )
        .unwrap();
        assert_eq!(read_meta(&part), Some(meta("didadit", 5, Some("ab"))));
        // Ohne Zusatzwerte werden die Zusatzfelder nicht geschrieben.
        write_meta(&part, &meta("yapp", 5, None)).unwrap();
        let json = std::fs::read_to_string(tmp.path().join("a.bin.part.json")).unwrap();
        assert_eq!(json, r#"{"protocol":"yapp","size":5,"md5":null}"#);
        let m = hm_meta(10, "aa", 7, "0102abcd");
        write_meta(&part, &m).unwrap();
        assert_eq!(read_meta(&part), Some(m));
    }

    #[test]
    fn find_resume_by_hash_matches_regardless_of_name() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        let open = OpenParts::default();
        let p = d.join("ganz anders.txt.part");
        std::fs::write(&p, vec![1u8; 40]).unwrap();
        write_meta(&p, &hm_meta(100, "abcd", 80, "01020304")).unwrap();
        let find = |proto: &str, size, sha: &str, ss, tag: &str, o: &OpenParts| {
            find_resume_by_hash(d, proto, size, sha, ss, tag, o)
        };
        assert_eq!(
            find("hamterm", 100, "ABCD", 80, "01020304", &open),
            Some((p.clone(), 40))
        );
        assert_eq!(find("didadit", 100, "abcd", 80, "01020304", &open), None);
        assert_eq!(find("hamterm", 101, "abcd", 80, "01020304", &open), None);
        assert_eq!(find("hamterm", 100, "abce", 80, "01020304", &open), None);
        assert_eq!(find("hamterm", 100, "abcd", 81, "01020304", &open), None);
        assert_eq!(find("hamterm", 100, "abcd", 80, "01020305", &open), None);
        // Offen: übergangen.
        let c = open.claim(&p);
        assert_eq!(find("hamterm", 100, "abcd", 80, "01020304", &open), None);
        drop(c);
        // Schon vollständig (have == stream_size) bzw. leer: kein Fortsetzen.
        std::fs::write(&p, vec![1u8; 80]).unwrap();
        assert_eq!(find("hamterm", 100, "abcd", 80, "01020304", &open), None);
        std::fs::write(&p, b"").unwrap();
        assert_eq!(find("hamterm", 100, "abcd", 80, "01020304", &open), None);
        // DIDADIT-Teildatei mit gleicher Größe: nie ein Treffer.
        let q = d.join("q.bin.part");
        std::fs::write(&q, vec![1u8; 10]).unwrap();
        write_meta(&q, &meta("didadit", 100, Some("abcd"))).unwrap();
        assert_eq!(find("hamterm", 100, "abcd", 80, "01020304", &open), None);
    }

    /// Setzt die Änderungszeit von `path` um `days` Tage zurück.
    pub(crate) fn age(path: &Path, days: u64) {
        let f = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        let t = std::time::SystemTime::now() - std::time::Duration::from_secs(days * 86_400);
        f.set_modified(t).unwrap();
    }

    #[test]
    fn sweep_parts_removes_only_old_parts_of_protocol() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        let week = std::time::Duration::from_secs(7 * 86_400);
        let mk = |name: &str, m: &PartMeta, days: u64| {
            let p = d.join(name);
            std::fs::write(&p, b"123").unwrap();
            write_meta(&p, m).unwrap();
            if days > 0 {
                age(&meta_path(&p), days);
            }
            p
        };
        let old = mk("alt.bin.part", &hm_meta(5, "aa", 5, "00"), 8);
        let fresh = mk("neu.bin.part", &hm_meta(5, "aa", 5, "00"), 0);
        let dida = mk("d.bin.part", &meta("didadit", 5, None), 8);
        std::fs::write(d.join("ohne.part"), b"1").unwrap();
        assert_eq!(sweep_parts(d, "hamterm", week), 1);
        assert!(!old.exists() && !meta_path(&old).exists());
        assert!(fresh.exists() && meta_path(&fresh).exists());
        assert!(dida.exists() && meta_path(&dida).exists());
        assert!(d.join("ohne.part").exists());
        assert_eq!(sweep_parts(&d.join("fehlt"), "hamterm", week), 0);
    }

    #[test]
    fn part_meta_roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        let part = tmp.path().join("a.bin.part");
        assert_eq!(read_meta(&part), None);
        let m = meta("didadit", 300, Some("0123abcd"));
        write_meta(&part, &m).unwrap();
        assert!(tmp.path().join("a.bin.part.json").exists());
        assert_eq!(read_meta(&part), Some(m));
        let m = meta("yapp", 5, None);
        write_meta(&part, &m).unwrap();
        assert_eq!(read_meta(&part), Some(m));
        std::fs::write(tmp.path().join("a.bin.part.json"), b"kaputt").unwrap();
        assert_eq!(read_meta(&part), None);
    }

    #[test]
    fn find_resume_matches_name_protocol_size_md5() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        let part = d.join("a.bin.part");
        std::fs::write(&part, vec![7u8; 100]).unwrap();
        write_meta(&part, &meta("didadit", 300, Some("abcd"))).unwrap();
        assert_eq!(
            find_resume(
                d,
                "a.bin",
                "didadit",
                300,
                Some("abcd"),
                &OpenParts::default()
            ),
            Some((part.clone(), 100))
        );
        // MD5 Groß/klein egal.
        assert_eq!(
            find_resume(
                d,
                "a.bin",
                "didadit",
                300,
                Some("ABCD"),
                &OpenParts::default()
            ),
            Some((part.clone(), 100))
        );
        assert_eq!(
            find_resume(d, "a.bin", "yapp", 300, Some("abcd"), &OpenParts::default()),
            None
        );
        assert_eq!(
            find_resume(
                d,
                "a.bin",
                "didadit",
                301,
                Some("abcd"),
                &OpenParts::default()
            ),
            None
        );
        assert_eq!(
            find_resume(
                d,
                "a.bin",
                "didadit",
                300,
                Some("abce"),
                &OpenParts::default()
            ),
            None
        );
        assert_eq!(
            find_resume(d, "a.bin", "didadit", 300, None, &OpenParts::default()),
            None
        );
        assert_eq!(
            find_resume(
                d,
                "b.bin",
                "didadit",
                300,
                Some("abcd"),
                &OpenParts::default()
            ),
            None
        );
        // Mehr vorhanden als angekündigt.
        write_meta(&part, &meta("didadit", 99, Some("abcd"))).unwrap();
        assert_eq!(
            find_resume(
                d,
                "a.bin",
                "didadit",
                99,
                Some("abcd"),
                &OpenParts::default()
            ),
            None
        );
        // Leere Teildatei.
        std::fs::write(&part, b"").unwrap();
        write_meta(&part, &meta("didadit", 300, Some("abcd"))).unwrap();
        assert_eq!(
            find_resume(
                d,
                "a.bin",
                "didadit",
                300,
                Some("abcd"),
                &OpenParts::default()
            ),
            None
        );
        // Fehlende Begleitdatei.
        std::fs::write(&part, vec![7u8; 100]).unwrap();
        std::fs::remove_file(d.join("a.bin.part.json")).unwrap();
        assert_eq!(
            find_resume(
                d,
                "a.bin",
                "didadit",
                300,
                Some("abcd"),
                &OpenParts::default()
            ),
            None
        );
        // Nummerierte Teildatei (`a (2).bin`), YAPP ohne MD5.
        let p2 = d.join("a (2).bin.part");
        std::fs::write(&p2, vec![1u8; 10]).unwrap();
        write_meta(&p2, &meta("yapp", 50, None)).unwrap();
        assert_eq!(
            find_resume(d, "a.bin", "yapp", 50, None, &OpenParts::default()),
            Some((p2, 10))
        );
        assert_eq!(
            find_resume(d, "a.bin", "yapp", 50, Some("x"), &OpenParts::default()),
            None
        );
    }

    #[test]
    fn find_resume_skips_open_parts() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        let open = OpenParts::default();
        let p1 = d.join("a.bin.part");
        let p2 = d.join("a (2).bin.part");
        for p in [&p1, &p2] {
            std::fs::write(p, vec![1u8; 10]).unwrap();
            write_meta(p, &meta("yapp", 50, None)).unwrap();
        }
        let c1 = open.claim(&p1);
        assert!(open.is_open(&p1));
        assert_eq!(
            find_resume(d, "a.bin", "yapp", 50, None, &open),
            Some((p2.clone(), 10))
        );
        let c2 = open.claim(&p2);
        assert_eq!(find_resume(d, "a.bin", "yapp", 50, None, &open), None);
        // Freigabe beim Fallenlassen (auch über Klone der Menge).
        drop(c1);
        assert!(!open.is_open(&p1));
        assert_eq!(
            find_resume(d, "a.bin", "yapp", 50, None, &open.clone()),
            Some((p1, 10))
        );
        drop(c2);
        assert!(!open.is_open(&p2));
    }

    #[test]
    fn discard_partial_rejects_path_outside_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let dl = tmp.path().join("dl");
        let other = tmp.path().join("anders");
        std::fs::create_dir_all(&dl).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        for d in [&dl, &other, &tmp.path().to_path_buf()] {
            std::fs::write(d.join("x.part"), b"1").unwrap();
            std::fs::write(d.join("x.part.json"), b"{}").unwrap();
        }
        assert!(discard_partial(&dl, &dl.join("..").join("x")).is_err());
        assert!(discard_partial(&dl, Path::new(r"..\x")).is_err());
        assert!(discard_partial(&dl, &other.join("x")).is_err());
        assert!(other.join("x.part").exists() && other.join("x.part.json").exists());
        assert!(tmp.path().join("x.part").exists());
        assert!(dl.join("x.part").exists());
        discard_partial(&dl, &dl.join("x")).unwrap();
        assert!(!dl.join("x.part").exists());
        assert!(!dl.join("x.part.json").exists());
        // Schon weg: kein Fehler.
        discard_partial(&dl, &dl.join("x")).unwrap();
    }

    #[test]
    fn zip_vorschlag() {
        assert!(!suggest_zip("a.JPG"));
        assert!(suggest_zip("a.txt"));
        assert!(suggest_zip("ohne_endung"));
        for n in [
            "a.zip", "a.7z", "a.rar", "a.gz", "a.tar.gz", "a.bz2", "a.xz", "a.jpeg", "a.png",
            "a.gif", "a.mp3", "a.ogg", "a.pdf", "a.docx", "a.xlsx", "a.pptx", "a.odt",
        ] {
            assert!(!suggest_zip(n), "{n}");
        }
    }
}
