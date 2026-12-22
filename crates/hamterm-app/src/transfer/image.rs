//! Bildaufbereitung vor dem Senden (Phase 5b): JPEG/PNG lesen, EXIF-Ausrichtung
//! anwenden, verkleinern und als progressives JPEG ohne Metadaten ablegen.

use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageReader, Limits};
use serde::Serialize;

/// Größtes zulässiges Eingangsbild in Pixeln (Breite mal Höhe).
pub const MAX_INPUT_PIXELS: u64 = 50_000_000;

/// Obergrenze für Speicher beim Dekodieren (schützt vor erfundenen Kopfdaten).
const MAX_DECODE_ALLOC: u64 = 400 * 1024 * 1024;

/// Größte zulässige Kantenlänge laut Kopfdaten.
const MAX_SIDE: u32 = 65_535;

/// Ergebnis der Aufbereitung: fertige JPEG-Datei und ihre Maße.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PreparedImage {
    pub path: PathBuf,
    pub bytes: u64,
    pub width: u32,
    pub height: u32,
}

/// Ist der Name ein unterstütztes Bild (.jpg, .jpeg, .png; Groß/klein egal)?
pub fn is_image_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".jpg", ".jpeg", ".png"].iter().any(|e| lower.ends_with(e))
}

/// Ist der Name ein JPEG (.jpg, .jpeg; Groß/klein egal)?
pub fn is_jpeg_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".jpg") || lower.ends_with(".jpeg")
}

/// Größte Datei, die die Vorschau beim Empfang liest.
pub const MAX_PARTIAL_BYTES: u64 = 10 * 1024 * 1024;

/// JPEG-Ende (EOI).
const EOI: [u8; 2] = [0xFF, 0xD9];

/// Hängt `FF D9` an, wenn es am Ende fehlt (Decoder zeigen dann den
/// bisher empfangenen Teil eines progressiven JPEG).
pub fn close_jpeg(data: &mut Vec<u8>) {
    if !data.ends_with(&EOI) {
        data.extend_from_slice(&EOI);
    }
}

/// Liest höchstens `MAX_PARTIAL_BYTES` aus einer gewöhnlichen Datei (kein Link).
fn read_limited(path: &Path) -> Result<Vec<u8>, String> {
    let meta = std::fs::symlink_metadata(path)
        .map_err(|e| format!("Bild {} nicht lesbar: {e}", path.display()))?;
    if !meta.file_type().is_file() {
        return Err(format!("{} ist keine gewöhnliche Datei", path.display()));
    }
    let f = std::fs::File::open(path)
        .map_err(|e| format!("Bild {} nicht lesbar: {e}", path.display()))?;
    let mut data = Vec::new();
    std::io::Read::read_to_end(
        &mut std::io::Read::take(f, MAX_PARTIAL_BYTES + 1),
        &mut data,
    )
    .map_err(|e| format!("Bild {} nicht lesbar: {e}", path.display()))?;
    if data.len() as u64 > MAX_PARTIAL_BYTES {
        return Err("Bild zu groß für die Vorschau".into());
    }
    Ok(data)
}

/// Vorschau eines (teilweise) empfangenen JPEG als `data:`-URL: aus
/// `<target>.part`, falls vorhanden, sonst aus `<target>`; fehlt `FF D9`
/// am Ende, wird es angehängt. Nur direkt in `dir` (Download-Ordner), nur
/// JPEG-Namen, nur ungepackte Ströme, höchstens `MAX_PARTIAL_BYTES`.
pub fn partial_image(dir: &Path, target: &Path) -> Result<String, String> {
    use base64::Engine as _;
    let path = crate::transfer::files::in_download_dir(dir, target)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !is_jpeg_name(&name) {
        return Err(format!("{name} ist kein JPEG"));
    }
    let mut part = path.clone().into_os_string();
    part.push(".part");
    let part = PathBuf::from(part);
    let src = if std::fs::symlink_metadata(&part).is_ok() {
        let packed = crate::transfer::files::read_meta(&part).and_then(|m| m.deflate);
        if packed == Some(true) {
            return Err("Gepackter Strom – Vorschau erst am Ende".into());
        }
        part
    } else {
        path
    };
    let mut data = read_limited(&src)?;
    if data.is_empty() {
        return Err("Noch keine Bilddaten".into());
    }
    close_jpeg(&mut data);
    Ok(format!(
        "data:image/jpeg;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&data)
    ))
}

/// Größtes Bild aus der Zwischenablage (Bytes der PNG/JPEG-Datei).
pub const MAX_PASTE_BYTES: usize = 32 * 1024 * 1024;

/// Legt ein Bild aus der Zwischenablage (PNG oder JPEG, am Inhalt erkannt)
/// als `image-JJJJMMTT-hhmmss.png|jpg` in `out_dir` ab und gibt den Pfad
/// zurück; danach läuft es wie eine gewählte Datei durch [`prepare`].
pub fn save_pasted(bytes: &[u8], out_dir: &Path) -> Result<PathBuf, String> {
    if bytes.is_empty() {
        return Err("Keine Bilddaten in der Zwischenablage".into());
    }
    if bytes.len() > MAX_PASTE_BYTES {
        return Err("Bild zu groß".into());
    }
    let ext = match image::guess_format(bytes) {
        Ok(image::ImageFormat::Png) => "png",
        Ok(image::ImageFormat::Jpeg) => "jpg",
        _ => return Err("Bildformat nicht unterstützt (nur PNG und JPEG)".into()),
    };
    ensure_private_dir(out_dir)?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let (path, mut out) = create_unique(out_dir, &format!("image-{stamp}.{ext}"))?;
    out.write_all(bytes)
        .map_err(|e| format!("Bild nicht schreibbar: {e}"))?;
    Ok(path)
}

/// Rohe RGBA-Pixel aus der Zwischenablage des Systems (z. B. unter Linux,
/// wo die Oberfläche das Bild nicht als Datei liefert) als PNG.
pub fn rgba_to_png(width: u32, height: u32, rgba: Vec<u8>) -> Result<Vec<u8>, String> {
    let img = image::RgbaImage::from_raw(width, height, rgba)
        .ok_or_else(|| "Keine Bilddaten in der Zwischenablage".to_string())?;
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|e| format!("Bild nicht lesbar: {e}"))?;
    if png.len() > MAX_PASTE_BYTES {
        return Err("Bild zu groß".into());
    }
    Ok(png)
}

/// Bereitet `src` auf und legt das Ergebnis in `out_dir` ab.
/// `max_px`: längste Seite (nur verkleinern); `None` = Originalgröße.
pub fn prepare(
    src: &Path,
    max_px: Option<u32>,
    quality: u8,
    out_dir: &Path,
) -> Result<PreparedImage, String> {
    if !(1..=100).contains(&quality) {
        return Err("Qualität muss zwischen 1 und 100 liegen".into());
    }
    let file = std::fs::File::open(src)
        .map_err(|e| format!("Bild {} nicht lesbar: {e}", src.display()))?;
    let reader = ImageReader::new(BufReader::new(file))
        .with_guessed_format()
        .map_err(|e| format!("Bild nicht lesbar: {e}"))?;
    let mut decoder = reader
        .into_decoder()
        .map_err(|e| format!("Bild nicht lesbar: {e}"))?;
    // Größe aus dem Kopf prüfen, bevor etwas dekodiert wird.
    let (w, h) = decoder.dimensions();
    if w > MAX_SIDE || h > MAX_SIDE || u64::from(w) * u64::from(h) > MAX_INPUT_PIXELS {
        return Err("Bild zu groß".into());
    }
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_DECODE_ALLOC);
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    decoder
        .set_limits(limits)
        .map_err(|e| format!("Bild nicht lesbar: {e}"))?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut img =
        DynamicImage::from_decoder(decoder).map_err(|e| format!("Bild nicht lesbar: {e}"))?;

    if let Some(m) = max_px {
        let m = m.max(1);
        if img.width().max(img.height()) > m {
            img = img.resize(m, m, FilterType::Triangle);
        }
    }
    // Erst verkleinern (kleinere Kopie), dann drehen; das Ergebnis ist gleich.
    img.apply_orientation(orientation);
    let (w, h) = (img.width(), img.height());
    let rgb = flatten_to_rgb(&img);
    let too_big = || "Bild zu groß".to_string();
    let (w16, h16) = (
        u16::try_from(w).map_err(|_| too_big())?,
        u16::try_from(h).map_err(|_| too_big())?,
    );

    let mut jpeg = Vec::new();
    let mut enc = jpeg_encoder::Encoder::new(&mut jpeg, quality);
    enc.set_progressive(true);
    enc.encode(&rgb, w16, h16, jpeg_encoder::ColorType::Rgb)
        .map_err(|e| format!("JPEG-Kodierung fehlgeschlagen: {e}"))?;

    ensure_private_dir(out_dir)?;
    let stem = src
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "bild".into());
    let tag = max_px.map_or_else(|| "orig".to_string(), |m| m.to_string());
    let (path, mut out) = create_unique(out_dir, &format!("{stem}-{tag}.jpg"))?;
    out.write_all(&jpeg)
        .map_err(|e| format!("Ergebnis nicht schreibbar: {e}"))?;
    Ok(PreparedImage {
        path,
        bytes: jpeg.len() as u64,
        width: w,
        height: h,
    })
}

/// RGB-Bytes; Transparenz wird auf Weiß gerechnet (JPEG kennt keinen Alphakanal).
fn flatten_to_rgb(img: &DynamicImage) -> Vec<u8> {
    if !img.color().has_alpha() {
        return img.to_rgb8().into_raw();
    }
    let rgba = img.to_rgba8();
    let mut out = Vec::with_capacity(rgba.len() / 4 * 3);
    for p in rgba.pixels() {
        let a = u32::from(p[3]);
        for c in &p.0[..3] {
            out.push(((u32::from(*c) * a + 255 * (255 - a) + 127) / 255) as u8);
        }
    }
    out
}

/// Zwischenordner der Aufbereitung: je Nutzer (`<Cache>/img`). Ohne
/// Cache-Ordner gibt es keinen (kein Ausweichen auf den gemeinsamen Temp-Ordner).
pub fn temp_dir() -> Option<PathBuf> {
    img_dir_in(
        directories::ProjectDirs::from("at", "oe2wao", "hamterm")
            .as_ref()
            .map(|d| d.cache_dir()),
    )
}

fn img_dir_in(cache: Option<&Path>) -> Option<PathBuf> {
    cache.map(|c| c.join("img"))
}

/// Ist `dir` ein echter Ordner (kein Link, den ein anderer Nutzer untergeschoben haben könnte)?
fn is_real_dir(dir: &Path) -> bool {
    std::fs::symlink_metadata(dir).is_ok_and(|m| m.file_type().is_dir())
}

/// Legt den Ordner an (Unix: Modus 0700) und prüft, dass er ein echter Ordner
/// ist, dem der aktuelle Nutzer gehört; Gruppen-/Fremdrechte werden entfernt.
fn ensure_private_dir(dir: &Path) -> Result<(), String> {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(dir)
        .map_err(|e| format!("Ausgabeordner nicht anlegbar: {e}"))?;
    let meta =
        std::fs::symlink_metadata(dir).map_err(|e| format!("Ausgabeordner nicht prüfbar: {e}"))?;
    if !meta.file_type().is_dir() {
        return Err("Ausgabeordner ist kein gewöhnlicher Ordner".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        // SAFETY: geteuid hat keine Voraussetzungen und kann nicht fehlschlagen.
        let euid = unsafe { libc::geteuid() };
        if meta.uid() != euid {
            return Err("Ausgabeordner gehört einem anderen Nutzer".into());
        }
        if meta.mode() & 0o077 != 0 {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
                .map_err(|e| format!("Ausgabeordner nicht absicherbar: {e}"))?;
        }
    }
    Ok(())
}

/// Legt eine neue Datei an (`create_new`, Unix: 0600); bei Namensgleichheit
/// weicht sie auf `stem (n).ext` aus. Kein Überschreiben, kein Folgen von Links;
/// ein hängender Link zählt als belegt.
fn create_unique(dir: &Path, name: &str) -> Result<(PathBuf, std::fs::File), String> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    for n in 1..=1000u32 {
        let path = if n == 1 {
            dir.join(name)
        } else {
            dir.join(format!("{stem} ({n}){ext}"))
        };
        if std::fs::symlink_metadata(&path).is_ok() {
            continue;
        }
        match opts.open(&path) {
            Ok(f) => return Ok((path, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("Ergebnis nicht schreibbar: {e}")),
        }
    }
    Err("Kein freier Dateiname im Ausgabeordner".into())
}

/// Räumt Dateien in `out_dir` auf, die älter als `max_age` sind (best effort).
pub fn sweep_temp(out_dir: &Path, max_age: Duration) {
    if !is_real_dir(out_dir) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(out_dir) else {
        return;
    };
    let now = SystemTime::now();
    for e in entries.flatten() {
        let Ok(meta) = e.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let old = meta
            .modified()
            .ok()
            .and_then(|m| now.duration_since(m).ok())
            .is_some_and(|age| age > max_age);
        if old {
            if let Err(err) = std::fs::remove_file(e.path()) {
                tracing::debug!("Bild-Zwischendatei {:?} nicht gelöscht: {err}", e.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(w: u32, h: u32) -> image::RgbImage {
        image::RgbImage::from_fn(w, h, |x, y| {
            image::Rgb([
                (x * 255 / w) as u8,
                (y * 255 / h) as u8,
                ((x * 7 + y * 13) % 256) as u8,
            ])
        })
    }

    fn write_png(dir: &Path, w: u32, h: u32) -> PathBuf {
        let p = dir.join("test.png");
        gradient(w, h).save(&p).unwrap();
        p
    }

    fn has(hay: &[u8], needle: &[u8]) -> bool {
        hay.windows(needle.len()).any(|w| w == needle)
    }

    #[test]
    fn pasted_png_is_saved_and_preparable() {
        let d = tempfile::tempdir().unwrap();
        let mut png = Vec::new();
        gradient(400, 300)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let out = d.path().join("img");
        let p = save_pasted(&png, &out).unwrap();
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            name.starts_with("image-") && name.ends_with(".png"),
            "{name}"
        );
        assert_eq!(std::fs::read(&p).unwrap(), png);
        // Zweites Einfügen in derselben Sekunde überschreibt nichts.
        let q = save_pasted(&png, &out).unwrap();
        assert_ne!(p, q);
        let r = prepare(&p, Some(320), 60, &out).unwrap();
        assert_eq!((r.width, r.height), (320, 240));
    }

    #[test]
    fn clipboard_rgba_becomes_png() {
        let png = rgba_to_png(3, 2, vec![200; 3 * 2 * 4]).unwrap();
        assert_eq!(image::guess_format(&png).unwrap(), image::ImageFormat::Png);
        let back = image::load_from_memory(&png).unwrap();
        assert_eq!((back.width(), back.height()), (3, 2));
        // Pixelzahl passt nicht zur Größe.
        assert!(rgba_to_png(3, 2, vec![0; 5]).is_err());
    }

    #[test]
    fn pasted_jpeg_keeps_jpg_extension() {
        let d = tempfile::tempdir().unwrap();
        let mut jpg = Vec::new();
        gradient(16, 16)
            .write_to(
                &mut std::io::Cursor::new(&mut jpg),
                image::ImageFormat::Jpeg,
            )
            .unwrap();
        let p = save_pasted(&jpg, d.path()).unwrap();
        assert_eq!(p.extension().unwrap(), "jpg");
    }

    #[test]
    fn pasted_non_image_or_too_big_is_refused() {
        let d = tempfile::tempdir().unwrap();
        assert!(save_pasted(b"", d.path()).is_err());
        assert!(save_pasted(b"hallo welt", d.path())
            .unwrap_err()
            .contains("nicht unterstützt"));
        let mut big = vec![0u8; MAX_PASTE_BYTES + 1];
        big[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        assert_eq!(save_pasted(&big, d.path()).unwrap_err(), "Bild zu groß");
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
    }

    #[test]
    fn png_to_progressive_jpeg() {
        let d = tempfile::tempdir().unwrap();
        let src = write_png(d.path(), 800, 600);
        let out = d.path().join("out");
        let r = prepare(&src, Some(320), 70, &out).unwrap();
        assert_eq!((r.width, r.height), (320, 240));
        assert_eq!(r.path.file_name().unwrap(), "test-320.jpg");
        let data = std::fs::read(&r.path).unwrap();
        assert_eq!(r.bytes, data.len() as u64);
        assert_eq!(&data[..2], &[0xFF, 0xD8]);
        assert!(has(&data, &[0xFF, 0xC2]));
        assert!(!has(&data, &[0xFF, 0xC0]));
    }

    #[test]
    fn no_upscale() {
        let d = tempfile::tempdir().unwrap();
        let src = write_png(d.path(), 200, 100);
        let r = prepare(&src, Some(1024), 70, &d.path().join("o")).unwrap();
        assert_eq!((r.width, r.height), (200, 100));
        let r = prepare(&src, None, 70, &d.path().join("o")).unwrap();
        assert_eq!((r.width, r.height), (200, 100));
        assert_eq!(r.path.file_name().unwrap(), "test-orig.jpg");
    }

    /// JPEG mit EXIF-APP1 (Ausrichtung `orient`) erzeugen.
    fn exif_jpeg(path: &Path, w: u16, h: u16, orient: u16) {
        let rgb = gradient(w.into(), h.into()).into_raw();
        let mut exif = b"Exif\0\0MM\0\x2A\0\0\0\x08\0\x01".to_vec();
        exif.extend_from_slice(&[0x01, 0x12, 0, 3, 0, 0, 0, 1]);
        exif.extend_from_slice(&orient.to_be_bytes());
        exif.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        let mut buf = Vec::new();
        let mut enc = jpeg_encoder::Encoder::new(&mut buf, 80);
        enc.add_app_segment(1, exif).unwrap();
        enc.encode(&rgb, w, h, jpeg_encoder::ColorType::Rgb)
            .unwrap();
        std::fs::write(path, buf).unwrap();
    }

    #[test]
    fn exif_orientation_applied() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("foto.jpg");
        exif_jpeg(&src, 64, 32, 6);
        let r = prepare(&src, None, 80, &d.path().join("o")).unwrap();
        assert_eq!((r.width, r.height), (32, 64));
    }

    #[test]
    fn metadata_stripped() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("foto.jpg");
        exif_jpeg(&src, 64, 32, 1);
        assert!(has(&std::fs::read(&src).unwrap(), b"Exif\0\0"));
        let r = prepare(&src, None, 80, &d.path().join("o")).unwrap();
        let out = std::fs::read(&r.path).unwrap();
        assert!(!has(&out, b"Exif"));
        assert!(!has(&out, &[0xFF, 0xE1]));
    }

    #[test]
    fn too_many_pixels_rejected() {
        // Nur der Kopf eines PNG mit 10000x10000 (100 MP), keine Bilddaten.
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&10_000u32.to_be_bytes());
        ihdr.extend_from_slice(&10_000u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&ihdr);
        let mut crc = flate2::Crc::new();
        crc.update(b"IHDR");
        crc.update(&ihdr);
        png.extend_from_slice(&crc.sum().to_be_bytes());
        // Der Leser stoppt am ersten IDAT; ein winziger Platzhalter genügt.
        png.extend_from_slice(&4u32.to_be_bytes());
        png.extend_from_slice(b"IDAT");
        png.extend_from_slice(&[0; 4]);
        let mut crc = flate2::Crc::new();
        crc.update(b"IDAT");
        crc.update(&[0; 4]);
        png.extend_from_slice(&crc.sum().to_be_bytes());
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("riesig.png");
        std::fs::write(&src, &png).unwrap();
        assert_eq!(
            prepare(&src, None, 70, &d.path().join("o")),
            Err("Bild zu groß".to_string())
        );
    }

    #[test]
    fn quality_changes_size() {
        let d = tempfile::tempdir().unwrap();
        let src = write_png(d.path(), 400, 300);
        let o = d.path().join("o");
        let lo = prepare(&src, None, 20, &o).unwrap();
        let hi = prepare(&src, None, 95, &o).unwrap();
        assert!(lo.bytes < hi.bytes, "{} < {}", lo.bytes, hi.bytes);
        // Gleicher Zielname: der zweite Lauf weicht aus.
        assert_ne!(lo.path, hi.path);
    }

    #[test]
    fn names_and_invalid_quality() {
        assert!(is_image_name("A.JPG") && is_image_name("b.jpeg") && is_image_name("c.Png"));
        assert!(!is_image_name("d.gif") && !is_image_name("jpg"));
        let d = tempfile::tempdir().unwrap();
        let src = write_png(d.path(), 10, 10);
        assert!(prepare(&src, None, 0, d.path()).is_err());
        assert!(prepare(&src, None, 101, d.path()).is_err());
    }

    #[test]
    fn sweep_removes_only_old_files() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("neu.jpg"), b"x").unwrap();
        sweep_temp(d.path(), Duration::from_secs(3600));
        assert!(d.path().join("neu.jpg").exists());
        std::thread::sleep(Duration::from_millis(20));
        sweep_temp(d.path(), Duration::ZERO);
        assert!(!d.path().join("neu.jpg").exists());
        sweep_temp(&d.path().join("fehlt"), Duration::ZERO);
    }

    /// PNG-Kopf mit beliebigen Maßen, ohne Bilddaten.
    fn header_only_png(w: u32, h: u32) -> Vec<u8> {
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&w.to_be_bytes());
        ihdr.extend_from_slice(&h.to_be_bytes());
        ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
        for (kind, data) in [(b"IHDR", ihdr), (b"IDAT", vec![0; 4])] {
            png.extend_from_slice(&(data.len() as u32).to_be_bytes());
            png.extend_from_slice(kind);
            png.extend_from_slice(&data);
            let mut crc = flate2::Crc::new();
            crc.update(kind);
            crc.update(&data);
            png.extend_from_slice(&crc.sum().to_be_bytes());
        }
        png
    }

    #[test]
    fn too_wide_rejected_from_header() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("breit.png");
        // 70000 x 10 = 0,7 MP (unter der Pixelgrenze), aber zu breit.
        std::fs::write(&src, header_only_png(70_000, 10)).unwrap();
        assert_eq!(
            prepare(&src, None, 70, &d.path().join("o")),
            Err("Bild zu groß".to_string())
        );
    }

    #[test]
    fn output_dir_must_be_real_dir() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("datei");
        std::fs::write(&file, b"x").unwrap();
        let src = write_png(d.path(), 10, 10);
        assert!(prepare(&src, None, 70, &file).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_output_dir_rejected_and_not_swept() {
        let d = tempfile::tempdir().unwrap();
        let real = d.path().join("echt");
        std::fs::create_dir(&real).unwrap();
        std::fs::write(real.join("alt.jpg"), b"x").unwrap();
        let link = d.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let src = write_png(d.path(), 10, 10);
        assert!(prepare(&src, None, 70, &link).is_err());
        assert!(!real.join("test-orig.jpg").exists());
        std::thread::sleep(Duration::from_millis(20));
        sweep_temp(&link, Duration::ZERO);
        assert!(real.join("alt.jpg").exists());
    }

    #[cfg(unix)]
    #[test]
    fn output_dir_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let src = write_png(d.path(), 10, 10);
        let out = d.path().join("neu");
        let r = prepare(&src, None, 70, &out).unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&out), 0o700);
        assert_eq!(mode(&r.path), 0o600);
    }

    #[test]
    fn existing_name_is_never_overwritten() {
        let d = tempfile::tempdir().unwrap();
        let src = write_png(d.path(), 10, 10);
        let out = d.path().join("o");
        std::fs::create_dir(&out).unwrap();
        std::fs::write(out.join("test-orig.jpg"), b"fremd").unwrap();
        let r = prepare(&src, None, 70, &out).unwrap();
        assert_eq!(r.path.file_name().unwrap(), "test-orig (2).jpg");
        assert_eq!(std::fs::read(out.join("test-orig.jpg")).unwrap(), b"fremd");
    }

    #[test]
    fn no_cache_dir_is_error() {
        assert_eq!(img_dir_in(None), None);
        assert_eq!(
            img_dir_in(Some(Path::new("/c"))),
            Some(PathBuf::from("/c").join("img"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn create_unique_skips_dangling_symlink() {
        let d = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(d.path().join("fehlt"), d.path().join("a.jpg")).unwrap();
        let (p, _f) = create_unique(d.path(), "a.jpg").unwrap();
        assert_eq!(p, d.path().join("a (2).jpg"));
        assert!(!d.path().join("fehlt").exists());
    }

    #[cfg(unix)]
    #[test]
    fn loose_dir_mode_is_tightened() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let sub = d.path().join("img");
        std::fs::create_dir(&sub).unwrap();
        std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o755)).unwrap();
        ensure_private_dir(&sub).unwrap();
        assert_eq!(
            std::fs::metadata(&sub).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }
}
