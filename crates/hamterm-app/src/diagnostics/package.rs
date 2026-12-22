//! Diagnosepaket: ZIP mit `info.txt`, `settings.toml`, Protokollen,
//! Absturzberichten und optional Mitschnitten. Enthält nie Tresor,
//! Datenbank oder Sicherungen; der Benutzername wird in Textdateien
//! durch `<user>` ersetzt.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use zip::write::SimpleFileOptions;

/// Mitschnitte der letzten so vielen Tage kommen ins Paket.
pub const CAPTURE_DAYS: u64 = 3;
/// Alle Mitschnitte zusammen höchstens so groß.
pub const CAPTURE_MAX_BYTES: u64 = 20 * 1024 * 1024;

pub struct PackageInput<'a> {
    pub app_version: &'a str,
    pub os: String,
    pub arch: &'a str,
    pub webview: Option<String>,
    pub config_dir: &'a Path,
    pub logs_dir: &'a Path,
    pub capture_dir: Option<&'a Path>,
    pub include_captures: bool,
    pub user_name: Option<String>,
    /// Letzter Teil des Home-Ordners, falls er vom Benutzernamen abweicht.
    pub home_name: Option<String>,
    pub now: chrono::DateTime<chrono::Local>,
}

/// Ersetzt den Benutzernamen (Groß-/Kleinschreibung egal, ASCII) durch
/// `<user>`. Namen unter 2 Zeichen werden nicht ersetzt.
pub fn scrub_user(text: &str, user: &str) -> String {
    let user = user.trim();
    if user.chars().count() < 2 {
        return text.to_string();
    }
    let needle: Vec<char> = user.chars().collect();
    // Zeichenweiser Vergleich mit Unicode-Kleinschreibung ("Jürgen" = "JÜRGEN").
    let same = |a: char, b: char| a == b || a.to_lowercase().eq(b.to_lowercase());
    let mut out = String::with_capacity(text.len());
    let mut copied = 0; // Bytes von `text`, die schon in `out` stehen
    let mut prev: Option<char> = None;
    let mut it = text.char_indices().peekable();
    while let Some((start, c)) = it.next() {
        let mut end = start;
        let matched = {
            let mut probe = text[start..].char_indices();
            needle.iter().all(|&n| match probe.next() {
                Some((o, t)) if same(t, n) => {
                    end = start + o + t.len_utf8();
                    true
                }
                _ => false,
            })
        };
        // Nur an Wortgrenzen ersetzen ("mikesoft" bleibt).
        let before_ok = !prev.is_some_and(|p| p.is_alphanumeric());
        let after_ok = !text[end..]
            .chars()
            .next()
            .is_some_and(|a| a.is_alphanumeric());
        if matched && before_ok && after_ok {
            out.push_str(&text[copied..start]);
            out.push_str("<user>");
            copied = end;
            // Treffer überspringen
            while it.peek().is_some_and(|&(i, _)| i < end) {
                it.next();
            }
            prev = text[..end].chars().next_back();
        } else {
            prev = Some(c);
        }
    }
    out.push_str(&text[copied..]);
    out
}

/// Sucht rekursiv einen Schlüssel mit `password` oder `secret` im Namen.
fn find_secret_key(v: &toml::Value) -> Option<String> {
    match v {
        toml::Value::Table(t) => t.iter().find_map(|(k, v)| {
            let l = k.to_lowercase();
            if l.contains("password") || l.contains("secret") {
                Some(k.clone())
            } else {
                find_secret_key(v)
            }
        }),
        toml::Value::Array(a) => a.iter().find_map(find_secret_key),
        _ => None,
    }
}

/// Wählt Mitschnitte: `hamterm-*.pcap`, höchstens `days` Tage alt, neueste
/// zuerst, aufhören bevor die Summe `max_bytes` überschreitet.
fn select_captures(
    dir: &Path,
    now: SystemTime,
    days: u64,
    max_bytes: u64,
) -> Vec<(String, PathBuf)> {
    let limit = now.checked_sub(Duration::from_secs(days * 86_400));
    let mut files: Vec<(SystemTime, u64, String, PathBuf)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if !(name.starts_with("hamterm-") && name.ends_with(".pcap")) {
                return None;
            }
            let md = fs::symlink_metadata(e.path()).ok()?;
            if !md.is_file() {
                return None;
            }
            // Zukünftige Zeitstempel zählen als jetzt.
            let mtime = md.modified().ok()?.min(now);
            if limit.is_some_and(|l| mtime < l) {
                return None;
            }
            Some((mtime, md.len(), name, e.path()))
        })
        .collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    let mut total = 0u64;
    let mut out = Vec::new();
    for (_, len, name, path) in files {
        if total + len > max_bytes {
            continue;
        }
        total += len;
        out.push((name, path));
    }
    out
}

/// Protokolle und Absturzberichte im Protokollordner.
fn log_files(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut v: Vec<(String, PathBuf)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let ok = (name.starts_with("hamterm") && name.ends_with(".log"))
                || (name.starts_with("crash-") && name.ends_with(".txt"));
            (ok && fs::symlink_metadata(e.path()).is_ok_and(|m| m.is_file()))
                .then(|| (name, e.path()))
        })
        .collect();
    v.sort();
    v
}

pub fn build_package(input: &PackageInput, dest: &Path) -> Result<(), String> {
    build_package_with(input, dest, CAPTURE_DAYS, CAPTURE_MAX_BYTES)
}

fn build_package_with(
    input: &PackageInput,
    dest: &Path,
    days: u64,
    max_bytes: u64,
) -> Result<(), String> {
    let scrub = |s: &str| {
        let mut t = s.to_string();
        for u in input.user_name.iter().chain(input.home_name.iter()) {
            t = scrub_user(&t, u);
        }
        t
    };

    // Einstellungen lesen und prüfen, bevor etwas geschrieben wird. Ein
    // defektes oder unlesbares settings.toml darf das Paket nicht verhindern.
    let settings_path = input.config_dir.join("settings.toml");
    let mut notes = String::new();
    let settings = match fs::read_to_string(&settings_path) {
        Ok(text) => match toml::from_str::<toml::Table>(&text) {
            Ok(table) => {
                if let Some(k) = find_secret_key(&toml::Value::Table(table)) {
                    return Err(format!(
                        "Die Einstellungen enthalten das geheime Feld „{k}“; Paket nicht erstellt"
                    ));
                }
                Some(text)
            }
            Err(_) => {
                notes.push_str("Hinweis: settings.toml ist defekt und wurde ausgelassen.\n");
                None
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            notes.push_str("Hinweis: settings.toml fehlt (noch nicht gespeichert).\n");
            None
        }
        Err(e) => {
            notes.push_str(&format!(
                "Hinweis: settings.toml nicht lesbar ({}); ausgelassen.\n",
                e.kind()
            ));
            None
        }
    };

    let mut info = format!(
        "hamterm {}\nBetriebssystem: {}\nArchitektur: {}\nWebView: {}\nErstellt: {}\n\
         Einstellungsordner: {}\nProtokollordner: {}\n",
        input.app_version,
        input.os,
        input.arch,
        input.webview.as_deref().unwrap_or("unbekannt"),
        input.now.format("%Y-%m-%d %H:%M:%S"),
        input.config_dir.display(),
        input.logs_dir.display(),
    );
    info.push_str(&notes);

    let parent = match dest.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let nanos = std::time::SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let tmp = parent.join(format!(
        ".hamterm-diagnose-{}-{nanos}.tmp",
        std::process::id()
    ));
    let result = write_zip(
        input,
        &tmp,
        &info,
        settings.as_deref(),
        (days, max_bytes),
        &scrub,
    )
    .and_then(|()| fs::rename(&tmp, dest).map_err(|e| format!("Paket nicht gespeichert: {e}")));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

fn write_zip(
    input: &PackageInput,
    tmp: &Path,
    info: &str,
    settings: Option<&str>,
    (days, max_bytes): (u64, u64),
    scrub: &dyn Fn(&str) -> String,
) -> Result<(), String> {
    let err = |e: &dyn std::fmt::Display| format!("Paket nicht geschrieben: {e}");
    let file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(tmp)
        .map_err(|e| err(&e))?;
    let mut zip = zip::ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

    let mut add = |name: &str, data: &[u8]| -> Result<(), String> {
        zip.start_file(name, opts).map_err(|e| err(&e))?;
        zip.write_all(data).map_err(|e| err(&e))
    };

    add("info.txt", scrub(info).as_bytes())?;
    if let Some(s) = settings {
        add("settings.toml", scrub(s).as_bytes())?;
    }
    for (name, path) in log_files(input.logs_dir) {
        let bytes = fs::read(&path).map_err(|e| format!("{name} nicht lesbar: {e}"))?;
        add(
            &format!("logs/{name}"),
            scrub(&String::from_utf8_lossy(&bytes)).as_bytes(),
        )?;
    }
    if input.include_captures {
        if let Some(dir) = input.capture_dir {
            for (name, path) in select_captures(dir, input.now.into(), days, max_bytes) {
                let bytes = fs::read(&path).map_err(|e| format!("{name} nicht lesbar: {e}"))?;
                add(&format!("captures/{name}"), &bytes)?;
            }
        }
    }
    let file = zip.finish().map_err(|e| err(&e))?;
    file.sync_all().map_err(|e| err(&e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::io::Read;

    struct Env {
        _t: tempfile::TempDir,
        config: PathBuf,
        logs: PathBuf,
        caps: PathBuf,
        out: PathBuf,
    }

    fn env() -> Env {
        let t = tempfile::tempdir().unwrap();
        let r = t.path().to_path_buf();
        let config = r.join("config");
        let logs = r.join("data").join("logs");
        let caps = r.join("docs");
        for d in [&config, &logs, &caps] {
            fs::create_dir_all(d).unwrap();
        }
        Env {
            out: r.join("out.zip"),
            config,
            logs,
            caps,
            _t: t,
        }
    }

    fn input<'a>(e: &'a Env, captures: bool, user: Option<&str>) -> PackageInput<'a> {
        PackageInput {
            app_version: "0.1.0",
            os: "Windows 11".into(),
            arch: "x86_64",
            webview: None,
            config_dir: &e.config,
            logs_dir: &e.logs,
            capture_dir: Some(&e.caps),
            include_captures: captures,
            user_name: user.map(String::from),
            home_name: None,
            now: chrono::Local::now(),
        }
    }

    fn entries(p: &Path) -> Vec<String> {
        let mut z = zip::ZipArchive::new(File::open(p).unwrap()).unwrap();
        let mut v: Vec<String> = (0..z.len())
            .map(|i| z.by_index(i).unwrap().name().to_string())
            .collect();
        v.sort();
        v
    }

    fn read_entry(p: &Path, name: &str) -> String {
        let mut z = zip::ZipArchive::new(File::open(p).unwrap()).unwrap();
        let mut s = String::new();
        z.by_name(name).unwrap().read_to_string(&mut s).unwrap();
        s
    }

    #[test]
    fn package_contains_expected_files() {
        let e = env();
        fs::write(e.config.join("settings.toml"), "language = \"de\"\n").unwrap();
        fs::write(e.logs.join("hamterm.log"), "zeile\n").unwrap();
        fs::write(e.logs.join("crash-2026-01-01-000000.txt"), "boom").unwrap();
        fs::write(e.logs.join("last-start"), "x").unwrap();
        build_package(&input(&e, false, None), &e.out).unwrap();
        assert_eq!(
            entries(&e.out),
            [
                "info.txt",
                "logs/crash-2026-01-01-000000.txt",
                "logs/hamterm.log",
                "settings.toml"
            ]
        );
        assert!(read_entry(&e.out, "info.txt").contains("0.1.0"));
        let leftovers = fs::read_dir(e.out.parent().unwrap())
            .unwrap()
            .flatten()
            .filter(|f| f.file_name().to_string_lossy().ends_with(".tmp"))
            .count();
        assert_eq!(leftovers, 0);
    }

    #[test]
    fn missing_settings_noted_in_info() {
        let e = env();
        build_package(&input(&e, false, None), &e.out).unwrap();
        assert_eq!(entries(&e.out), ["info.txt"]);
        assert!(read_entry(&e.out, "info.txt").contains("settings.toml fehlt"));
    }

    #[test]
    fn package_never_contains_vault_or_db() {
        let e = env();
        fs::write(e.config.join("settings.toml"), "a = 1\n").unwrap();
        for n in ["vault.dat", "vault.key", "hamterm.db"] {
            fs::write(e.config.join(n), "GEHEIM").unwrap();
            fs::write(e.logs.join(n), "GEHEIM").unwrap();
        }
        fs::create_dir_all(e.config.join("backups")).unwrap();
        fs::write(e.config.join("backups").join("x.htbak"), "GEHEIM").unwrap();
        build_package(&input(&e, false, None), &e.out).unwrap();
        for n in entries(&e.out) {
            assert!(!n.contains("vault") && !n.contains(".db") && !n.contains("backup"));
        }
    }

    #[test]
    fn diagnostics_without_station_key() {
        use base64::Engine as _;
        use zeroize::Zeroizing;
        struct Xor;
        impl crate::vault::KeyProtector for Xor {
            fn protect(&self, key: &[u8]) -> Result<Vec<u8>, String> {
                Ok(key.iter().map(|b| b ^ 0x5A).collect())
            }
            fn unprotect(
                &self,
                blob: &[u8],
            ) -> Result<Zeroizing<Vec<u8>>, crate::vault::UnprotectError> {
                Ok(Zeroizing::new(blob.iter().map(|b| b ^ 0x5A).collect()))
            }
        }
        let e = env();
        fs::write(
            e.config.join("settings.toml"),
            "[station]\ncall = \"OE2WAO\"\n",
        )
        .unwrap();
        fs::write(e.logs.join("hamterm.log"), "zeile\n").unwrap();
        // Tresor wie in der App im Ordner der Einstellungen.
        let mut v = crate::vault::Vault::new(e.config.clone(), Box::new(Xor));
        let key = crate::keys::ensure_station_key(&mut v, "OE2WAO").unwrap();
        let (_, old_kc) = crate::keys::rotate(&mut v, "OE2WAO").unwrap();
        let old = crate::keys::old_keys(&mut v, "OE2WAO").unwrap();
        let new = crate::keys::station_key(&mut v, "OE2WAO").unwrap().unwrap();
        build_package(&input(&e, true, None), &e.out).unwrap();
        let mut needles: Vec<Vec<u8>> = Vec::new();
        for k in [&key, &old[0], &new] {
            let sk = k.to_bytes();
            needles.push(sk.to_vec());
            needles.push(
                base64::engine::general_purpose::STANDARD
                    .encode(sk.as_slice())
                    .into_bytes(),
            );
            let hex: String = sk.iter().map(|b| format!("{b:02x}")).collect();
            needles.push(hex.into_bytes());
        }
        needles.push(old_kc.sig_old.to_vec());
        let raw = fs::read(&e.out).unwrap();
        let mut z = zip::ZipArchive::new(File::open(&e.out).unwrap()).unwrap();
        let mut blobs = vec![("<zip>".to_string(), raw)];
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let mut data = Vec::new();
            f.read_to_end(&mut data).unwrap();
            blobs.push((f.name().to_string(), data));
        }
        for (name, data) in &blobs {
            assert!(!name.contains("vault"), "{name}");
            for n in &needles {
                assert!(
                    !data.windows(n.len()).any(|w| w == n.as_slice()),
                    "Schlüsselmaterial in {name}"
                );
            }
        }
    }

    #[test]
    fn captures_only_on_request_and_limited() {
        let e = env();
        let now = SystemTime::now();
        let set = |name: &str, age_h: u64, len: u64| {
            let f = File::create(e.caps.join(name)).unwrap();
            f.set_len(len).unwrap();
            f.set_modified(now - Duration::from_secs(age_h * 3600))
                .unwrap();
        };
        set("hamterm-a.pcap", 1, 100);
        set("hamterm-b.pcap", 2, 100);
        set("hamterm-c.pcap", 3, 100);
        set("hamterm-old.pcap", 4 * 24, 10);
        set("other.pcap", 1, 10);

        build_package(&input(&e, false, None), &e.out).unwrap();
        assert!(!entries(&e.out).iter().any(|n| n.starts_with("captures/")));

        // Größengrenze 250: die neuesten zwei passen, der dritte nicht mehr.
        build_package_with(&input(&e, true, None), &e.out, 3, 250).unwrap();
        let caps: Vec<_> = entries(&e.out)
            .into_iter()
            .filter(|n| n.starts_with("captures/"))
            .collect();
        assert_eq!(caps, ["captures/hamterm-a.pcap", "captures/hamterm-b.pcap"]);

        // Ohne enge Grenze: drei, der vier Tage alte fehlt.
        build_package(&input(&e, true, None), &e.out).unwrap();
        let n = entries(&e.out)
            .iter()
            .filter(|n| n.starts_with("captures/"))
            .count();
        assert_eq!(n, 3);
    }

    #[test]
    fn user_name_scrubbed_in_all_text_files() {
        let e = env();
        // Einstellungsordner mit dem Namen im Pfad: info.txt wird bereinigt.
        let named = e.config.parent().unwrap().join("Mike-cfg");
        fs::create_dir_all(&named).unwrap();
        fs::write(
            named.join("settings.toml"),
            "dir = \"C:\\\\Users\\\\Mike\\\\x\"\n",
        )
        .unwrap();
        fs::write(e.logs.join("hamterm.log"), "pfad C:\\Users\\MIKE\\a").unwrap();
        fs::write(e.logs.join("crash-1.txt"), "in /home/mike/b").unwrap();
        let mut i = input(&e, false, Some("Mike"));
        i.config_dir = &named;
        build_package(&i, &e.out).unwrap();
        for n in [
            "info.txt",
            "settings.toml",
            "logs/hamterm.log",
            "logs/crash-1.txt",
        ] {
            let t = read_entry(&e.out, n);
            assert!(!t.to_lowercase().contains("mike"), "{n}: {t}");
            assert!(t.contains("<user>"), "{n}: {t}");
        }
    }

    #[test]
    fn scrub_respects_word_boundaries() {
        assert_eq!(scrub_user("/home/mike/x", "Mike"), "/home/<user>/x");
        assert_eq!(scrub_user("user=MIKE, ok", "mike"), "user=<user>, ok");
        assert_eq!(scrub_user("mike", "mike"), "<user>");
        assert_eq!(
            scrub_user("mikesoft Mike2 amike", "mike"),
            "mikesoft Mike2 amike"
        );
        assert_eq!(
            scrub_user("C:\\Users\\Mike\\a", "mike"),
            "C:\\Users\\<user>\\a"
        );
    }

    #[test]
    fn scrub_unicode_names_case_insensitive() {
        assert_eq!(
            scrub_user("C:/Users/JÜRGEN/x", "Jürgen"),
            "C:/Users/<user>/x"
        );
        assert_eq!(
            scrub_user("jürgen und Jürgen", "JÜRGEN"),
            "<user> und <user>"
        );
        assert_eq!(scrub_user("Jürgens", "Jürgen"), "Jürgens");
    }

    #[test]
    fn corrupt_settings_left_out_but_package_built() {
        let e = env();
        fs::write(e.config.join("settings.toml"), "= kaputt [[\n").unwrap();
        fs::write(e.logs.join("hamterm.log"), "zeile\n").unwrap();
        build_package(&input(&e, false, None), &e.out).unwrap();
        assert_eq!(entries(&e.out), ["info.txt", "logs/hamterm.log"]);
        assert!(read_entry(&e.out, "info.txt").contains("defekt"));
    }

    #[test]
    fn oversized_capture_skipped_not_ending_selection() {
        let e = env();
        let now = SystemTime::now();
        let mk = |n: &str, h: u64, len: u64| {
            let f = File::create(e.caps.join(n)).unwrap();
            f.set_len(len).unwrap();
            f.set_modified(now - Duration::from_secs(h * 3600)).unwrap();
        };
        mk("hamterm-big.pcap", 1, 1000);
        mk("hamterm-small.pcap", 2, 10);
        let v = select_captures(&e.caps, now, 3, 100);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].0, "hamterm-small.pcap");
    }

    #[test]
    fn scrub_short_names_untouched() {
        assert_eq!(scrub_user("a b a", "a"), "a b a");
        assert_eq!(scrub_user("abc", ""), "abc");
    }

    #[test]
    fn settings_password_keys_rejected() {
        let e = env();
        fs::write(
            e.config.join("settings.toml"),
            "[x.y]\nSecret_Token = \"s\"\n",
        )
        .unwrap();
        let err = build_package(&input(&e, false, None), &e.out).unwrap_err();
        assert!(err.contains("Secret_Token"));
        assert!(!e.out.exists());
        fs::write(e.config.join("settings.toml"), "password = \"p\"\n").unwrap();
        assert!(build_package(&input(&e, false, None), &e.out).is_err());
        assert!(!e.out.exists());
    }
}
