//! Geländehöhe aus SRTM-Dateien (`.hgt`) wie bei aprsmap: Der Nutzer legt
//! die Dateien (z. B. `N47E013.hgt`) in `<Ordner>/srtm1`, `<Ordner>/srtm3`
//! oder direkt in `<Ordner>`; hamterm lädt nichts herunter.
//!
//! Format: quadratisches Raster vorzeichenbehafteter 16-Bit-Werte
//! (Big Endian, Meter), 3601² (1″) oder 1201² (3″), erste Zeile = Nordrand,
//! `-32768` = keine Angabe.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Unterordner im Datenordner.
pub const SRTM_DIR: &str = "srtm";
/// Unterordner, in denen gesucht wird (feinere Auflösung zuerst).
const SUBDIRS: [&str; 3] = ["srtm1", "srtm3", ""];
/// Fehlende Datei erst nach dieser Zeit erneut suchen (Nutzer kopiert nach).
const MISSING_RECHECK: Duration = Duration::from_secs(10);
/// Höchstzahl gemerkter Dateien; darüber wird die Liste geleert.
const OPEN_MAX: usize = 16;
const VOID: i16 = i16::MIN;

struct HgtFile {
    file: Mutex<File>,
    dim: u64,
}

enum Entry {
    Open(Arc<HgtFile>),
    Missing(Instant),
}

/// Höhenabfrage über die SRTM-Dateien eines Ordners.
pub struct Elevation {
    root: PathBuf,
    files: Mutex<HashMap<(i32, i32), Entry>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Dateiname der 1°-Kachel mit der Südwestecke `lat`/`lon`.
pub fn tile_name(lat: i32, lon: i32) -> String {
    format!(
        "{}{:02}{}{:03}.hgt",
        if lat >= 0 { 'N' } else { 'S' },
        lat.unsigned_abs(),
        if lon >= 0 { 'E' } else { 'W' },
        lon.unsigned_abs()
    )
}

/// Kantenlänge des Rasters nach der Dateigröße (`None` = kein SRTM-Raster).
fn dim_of(len: u64) -> Option<u64> {
    [3601u64, 1201].into_iter().find(|d| d * d * 2 == len)
}

impl Elevation {
    pub fn new(root: PathBuf) -> Self {
        Elevation {
            root,
            files: Mutex::new(HashMap::new()),
        }
    }

    /// Ordner der Höhendaten.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Anzahl der `.hgt`-Dateien in den durchsuchten Ordnern.
    pub fn file_count(&self) -> usize {
        SUBDIRS
            .iter()
            .filter_map(|d| std::fs::read_dir(self.root.join(d)).ok())
            .flatten()
            .filter_map(Result::ok)
            .filter(|e| {
                e.path()
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("hgt"))
                    && e.file_type().is_ok_and(|t| t.is_file())
            })
            .count()
    }

    fn open(&self, lat: i32, lon: i32) -> Option<Arc<HgtFile>> {
        let mut files = lock(&self.files);
        match files.get(&(lat, lon)) {
            Some(Entry::Open(f)) => return Some(f.clone()),
            Some(Entry::Missing(at)) if at.elapsed() < MISSING_RECHECK => return None,
            _ => {}
        }
        let name = tile_name(lat, lon);
        let names = [
            name.clone(),
            name.to_lowercase(),
            name.replace(".hgt", ".HGT"),
        ];
        let found = SUBDIRS
            .iter()
            .flat_map(|d| names.iter().map(move |n| self.root.join(d).join(n)))
            .find_map(|p| {
                let f = File::open(&p).ok()?;
                let dim = dim_of(f.metadata().ok()?.len())?;
                Some(Arc::new(HgtFile {
                    file: Mutex::new(f),
                    dim,
                }))
            });
        if files.len() >= OPEN_MAX {
            files.clear();
        }
        let entry = match &found {
            Some(f) => Entry::Open(f.clone()),
            None => Entry::Missing(Instant::now()),
        };
        files.insert((lat, lon), entry);
        found
    }

    /// Höhe in Metern (bilinear zwischen den vier Nachbarwerten); `None`
    /// ohne passende Datei oder ohne Angabe an dieser Stelle.
    pub fn height(&self, lat: f64, lon: f64) -> Option<f64> {
        if !lat.is_finite() || !lon.is_finite() || !(-90.0..90.0).contains(&lat) {
            return None;
        }
        if !(-180.0..180.0).contains(&lon) {
            return None;
        }
        let (ilat, ilon) = (lat.floor() as i32, lon.floor() as i32);
        let f = self.open(ilat, ilon)?;
        let last = (f.dim - 1) as f64;
        // Rundungsrest beim Rasterpunkt nicht als Nachbarzeile werten.
        let snap = |v: f64| {
            if (v - v.round()).abs() < 1e-6 {
                v.round()
            } else {
                v
            }
        };
        let fy = snap((f64::from(ilat + 1) - lat) * last);
        let fx = snap((lon - f64::from(ilon)) * last);
        let (r0, c0) = (fy.floor() as u64, fx.floor() as u64);
        let (r1, c1) = ((r0 + 1).min(f.dim - 1), (c0 + 1).min(f.dim - 1));
        let (dy, dx) = (fy - r0 as f64, fx - c0 as f64);
        let mut file = lock(&f.file);
        let mut sample = |r: u64, c: u64| -> Option<i16> {
            let mut b = [0u8; 2];
            file.seek(SeekFrom::Start((r * f.dim + c) * 2)).ok()?;
            file.read_exact(&mut b).ok()?;
            Some(i16::from_be_bytes(b)).filter(|v| *v != VOID)
        };
        let pts = [
            (sample(r0, c0), (1.0 - dy) * (1.0 - dx)),
            (sample(r0, c1), (1.0 - dy) * dx),
            (sample(r1, c0), dy * (1.0 - dx)),
            (sample(r1, c1), dy * dx),
        ];
        // Fehlende Werte auslassen und die Gewichte der übrigen hochrechnen.
        let (sum, weight) = pts
            .iter()
            .filter_map(|(v, w)| v.map(|v| (f64::from(v) * w, *w)))
            .fold((0.0, 0.0), |(s, g), (v, w)| (s + v, g + w));
        (weight > 1e-9).then_some(sum / weight)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1201²-Raster: Wert = Zeile + 1000, an (5, 5) keine Angabe.
    fn write_hgt(dir: &Path, name: &str) {
        let dim = 1201usize;
        let mut buf = Vec::with_capacity(dim * dim * 2);
        for r in 0..dim {
            for c in 0..dim {
                let v: i16 = if (r, c) == (5, 5) {
                    VOID
                } else {
                    1000 + r as i16
                };
                buf.extend_from_slice(&v.to_be_bytes());
            }
        }
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(name), buf).unwrap();
    }

    #[test]
    fn tile_names_like_srtm() {
        assert_eq!(tile_name(47, 13), "N47E013.hgt");
        assert_eq!(tile_name(-34, -58), "S34W058.hgt");
        assert_eq!(tile_name(0, -1), "N00W001.hgt");
    }

    #[test]
    fn height_from_srtm3_file() {
        let dir = tempfile::tempdir().unwrap();
        write_hgt(&dir.path().join("srtm3"), "N47E013.hgt");
        let e = Elevation::new(dir.path().to_path_buf());
        // Nordrand = Zeile 0, Südrand = Zeile 1200.
        assert_eq!(e.height(47.999_999_9, 13.5).map(f64::round), Some(1000.0));
        assert_eq!(e.height(47.0, 13.5), Some(2200.0));
        // Halbe Zeile zwischen 600 und 601.
        let mitte = 48.0 - 600.5 / 1200.0;
        assert!((e.height(mitte, 13.2).unwrap() - 1600.5).abs() < 1e-6);
        assert_eq!(e.file_count(), 1);
    }

    #[test]
    fn void_sample_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        write_hgt(dir.path(), "N47E013.hgt");
        let e = Elevation::new(dir.path().to_path_buf());
        // Genau auf dem fehlenden Wert (5, 5): Gewicht 1 ohne Angabe → keine Höhe.
        let lat = 48.0 - 5.0 / 1200.0;
        let lon = 13.0 + 5.0 / 1200.0;
        assert_eq!(e.height(lat, lon), None);
        // Daneben: nur die vorhandenen Nachbarn zählen.
        let h = e.height(lat - 0.5 / 1200.0, lon + 0.5 / 1200.0).unwrap();
        assert!((1005.0..=1006.0).contains(&h), "{h}");
    }

    #[test]
    fn missing_or_wrong_files_give_none() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("N10E010.hgt"), [0u8; 100]).unwrap();
        let e = Elevation::new(dir.path().to_path_buf());
        assert_eq!(e.height(47.5, 13.5), None);
        assert_eq!(e.height(10.5, 10.5), None);
        assert_eq!(e.height(f64::NAN, 0.0), None);
        assert_eq!(e.height(95.0, 0.0), None);
        assert_eq!(e.height(0.0, 180.0), None);
        // Nachkopierte Datei wird nach der Wartezeit gefunden (hier: neuer Speicher).
        write_hgt(dir.path(), "N47E013.hgt");
        let e = Elevation::new(dir.path().to_path_buf());
        assert!(e.height(47.5, 13.5).is_some());
    }
}
