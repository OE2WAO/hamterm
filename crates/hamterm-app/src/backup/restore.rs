//! Sicherung prüfen und einspielen.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use hamterm_ax25::Callsign;
use serde::Deserialize;
use zeroize::Zeroizing;

use super::format::{self, Contents, FormatError, Kind, Part};
use super::{
    is_db_part, normalize_parts, part_name, safety_create, BackupInfo, InspectError, Target,
    WorkDir, DB_FILE, GROUP_KEYS_BIN, SECRETS_JSON, SECRETS_VAULT, SETTINGS_FILE, STATION_KEY_FILE,
};
use super::{is_known_file, is_station_key_file};
use crate::settings::{PortKind, Settings};
use crate::store::SCHEMA_VERSION;
use crate::vault::StationSecrets;

#[derive(Clone, Debug, PartialEq)]
pub struct RestoreReport {
    /// Sicherung vor dem Einspielen.
    pub safety: PathBuf,
    /// Hinweise zum Einspielen, z. B. verworfene unlesbare Ports.
    pub notes: Vec<String>,
}

/// Prüft eine Sicherung und liefert ihre Kurzinfo.
pub fn inspect(path: &Path, password: Option<&str>) -> Result<BackupInfo, InspectError> {
    let (c, encrypted) = open(path, password)?;
    validate(&c)?;
    Ok(BackupInfo {
        encrypted,
        created: c.manifest.created,
        app_version: c.manifest.app_version,
        parts: c.manifest.parts,
    })
}

/// Spielt die gewählten `parts` ein. Reihenfolge: Prüfung → Sicherung vorher
/// → Datenbank-Teile (eine Transaktion) → Passwörter → Einstellungen.
pub fn restore(
    t: &mut dyn Target,
    path: &Path,
    password: Option<&str>,
    parts: &[Part],
    safety_dir: &Path,
) -> Result<RestoreReport, String> {
    let parts = normalize_parts(parts);
    if parts.is_empty() {
        return Err("Keine Teile gewählt".into());
    }
    // 1. Prüfung: bis zur Sicherung vorher wird nichts verändert.
    let (c, _) = open(path, password).map_err(|e| e.to_string())?;
    let (settings, notes) = validate(&c).map_err(|e| e.to_string())?;
    for p in &parts {
        if !c.manifest.parts.contains(p) {
            return Err(format!(
                "Teil {} ist nicht in der Sicherung enthalten",
                part_name(*p)
            ));
        }
    }
    let secrets = if parts.contains(&Part::Secrets) {
        let s = prepare_secrets(t, &c);
        t.release_vault();
        Some(s?)
    } else {
        None
    };
    // Stationsschlüssel: Datei schon in `validate` geprüft; der Tresor muss
    // nutzbar sein, bevor irgendetwas ersetzt wird.
    let station_key = if parts.contains(&Part::StationKey) {
        let usable = t.vault().is_some_and(|v| v.available());
        t.release_vault();
        if !usable {
            return Err("Stationsschlüssel kann auf diesem System nicht gespeichert werden – Teil Stationsschlüssel abwählen. Es wurde nichts eingespielt.".into());
        }
        let mut keys = Vec::new();
        for (name, data) in c.files.iter().filter(|(n, _)| is_station_key_file(n)) {
            let (mut call, key) = crate::keys::read_key_file(data, None)?;
            // Alte Sicherung (eine Datei): Schlüssel gehört dem
            // Standard-Rufzeichen der eingespielten Einstellungen (damals gab
            // es nur ein Rufzeichen).
            if name == STATION_KEY_FILE {
                if let Some(mc) = settings
                    .as_ref()
                    .and_then(|s| s.default_call())
                    .map(str::to_string)
                    .filter(|m| !m.trim().is_empty())
                {
                    call = mc;
                }
            }
            keys.push((call, key));
        }
        Some(keys)
    } else {
        None
    };
    // Gruppenschlüssel (nur zusammen mit Passwörtern), schon in `validate` geprüft.
    let group_keys = match (&secrets, c.files.get(GROUP_KEYS_BIN)) {
        (Some(_), Some(bin)) => crate::store::groupkeys::parse_group_keys_bin(bin)?,
        _ => Vec::new(),
    };
    let settings = settings.filter(|_| parts.contains(&Part::Settings));
    let mut notes = if settings.is_some() {
        notes
    } else {
        Vec::new()
    };
    let settings = settings.map(|mut s| {
        let local = Settings::load(t.settings_dir());
        notes.extend(drop_foreign_programs(&mut s, &local));
        s
    });

    // 2. Sicherung vorher; schlägt sie fehl, wird nicht eingespielt. Die
    // Quelle kann selbst eine Sicherung vor dem Einspielen sein: nie aufräumen.
    let safety = safety_create(t, safety_dir, Some(path)).map_err(|e| {
        format!("Sicherung vor dem Einspielen fehlgeschlagen ({e}); es wurde nichts eingespielt.")
    })?;
    let fail = |part: Part, why: String, changed: bool| -> String {
        if changed {
            format!(
                "Teilweise eingespielt: {} fehlgeschlagen ({why}). Der vorherige Stand liegt unter {}.",
                part_name(part),
                safety.display()
            )
        } else {
            format!(
                "Einspielen fehlgeschlagen: {} ({why}). Es wurde nichts ersetzt; der vorherige Stand liegt unter {}.",
                part_name(part),
                safety.display()
            )
        }
    };
    let mut changed = false;

    // 3. Datenbank-Teile in einer Transaktion.
    let db_parts: Vec<Part> = parts.iter().copied().filter(is_db_part).collect();
    if let Some(&first) = db_parts.first() {
        let db = c.files.get(DB_FILE).expect("geprüft");
        replace_db(t, db, &db_parts, safety_dir).map_err(|e| fail(first, e, false))?;
        changed = true;
        if db_parts.contains(&Part::Log) {
            t.reset_journal().map_err(|e| fail(Part::Log, e, true))?;
        }
    }

    // 4. Passwörter.
    if let Some(json) = secrets {
        let vault = t
            .vault()
            .ok_or_else(|| fail(Part::Secrets, "kein Tresor".into(), changed))?;
        let replaced = vault.replace_all(&json);
        t.release_vault();
        replaced.map_err(|e| fail(Part::Secrets, e, changed))?;
        // Gruppenschlüssel direkt aus dem Speicher versiegeln und vereinigen
        // (lokal lesbare Zeile gewinnt); nie Klartext in einer Datei.
        if !group_keys.is_empty() {
            let gk = (|| {
                let rows = t.store()?.group_key_rows()?;
                let plan = {
                    let vault = t.vault().ok_or_else(|| "kein Tresor".to_string())?;
                    crate::store::groupkeys::plan_import(&rows, vault, &group_keys)
                };
                t.release_vault();
                t.store()?
                    .group_key_apply(&plan?, t.now().timestamp_millis())
            })();
            gk.map_err(|e| fail(Part::Secrets, e, changed))?;
        }
    }

    // 4b. Stationsschlüssel (nach den Passwörtern: gewinnt gegen deren Stand).
    for (call, key) in station_key.into_iter().flatten() {
        let vault = t
            .vault()
            .ok_or_else(|| fail(Part::StationKey, "kein Tresor".into(), changed))?;
        let done = crate::keys::install_from_backup(vault, &call, &key);
        t.release_vault();
        if !done.map_err(|e| fail(Part::StationKey, e, changed))? {
            notes.push(format!(
                "Stationsschlüssel der Sicherung ist ein früherer Schlüssel von {call}; der aktuelle bleibt aktiv."
            ));
        }
    }

    // 5. Einstellungen. `apply_settings` kann die Datei schon geschrieben
    // haben, bevor es scheitert: darum immer als „teilweise“ melden.
    if let Some(s) = settings {
        t.apply_settings(s)
            .map_err(|e| fail(Part::Settings, e, true))?;
    }
    Ok(RestoreReport { safety, notes })
}

/// Eine Sicherung kann von fremder Hand stammen und darf kein Programm
/// eintragen, das hamterm startet: Modemprogramm und Argumente bleiben nur,
/// wenn sie beim selben Port schon hier so eingestellt sind. Liefert je
/// geleertem Port einen Hinweis.
fn drop_foreign_programs(restored: &mut Settings, local: &Settings) -> Vec<String> {
    let mut notes = Vec::new();
    for p in &mut restored.ports {
        let known = local.ports.iter().find(|q| q.id == p.id);
        let PortKind::ExternalModem { program, args, .. } = &mut p.kind else {
            continue;
        };
        if program.is_empty() && args.is_empty() {
            continue;
        }
        let same = matches!(
            known.map(|q| &q.kind),
            Some(PortKind::ExternalModem { program: a, args: b, .. }) if a == program && b == args
        );
        if !same {
            program.clear();
            args.clear();
            notes.push(format!(
                "Port „{}“: Modemprogramm aus der Sicherung nicht übernommen – bitte unter PORTS prüfen und neu eintragen",
                p.name
            ));
        }
    }
    notes
}

/// Liest, entschlüsselt und entpackt; nur bekannte Dateien bleiben übrig.
fn open(path: &Path, password: Option<&str>) -> Result<(Contents, bool), InspectError> {
    let data =
        std::fs::read(path).map_err(|e| InspectError::Other(format!("Datei nicht lesbar: {e}")))?;
    let kind = format::detect(&data).map_err(InspectError::Format)?;
    let zip = match kind {
        Kind::Encrypted => {
            let pw = password
                .filter(|p| !p.is_empty())
                .ok_or(InspectError::NeedsPassword)?;
            format::decrypt(&data, pw).map_err(InspectError::Format)?
        }
        Kind::Plain => Zeroizing::new(data),
    };
    let mut c = format::unpack(&zip).map_err(InspectError::Format)?;
    if c.manifest.kind.is_some() {
        return Err(InspectError::Other(
            "Das ist eine Rufzeichen-Datei, keine Sicherung".into(),
        ));
    }
    // `secrets.json` gibt es nur in verschlüsselten Sicherungen.
    if kind == Kind::Plain && c.files.contains_key(SECRETS_JSON) {
        return Err(damaged("Passwörter in ungeschützter Sicherung"));
    }
    if kind == Kind::Plain && c.files.contains_key(GROUP_KEYS_BIN) {
        return Err(damaged("Gruppenschlüssel in ungeschützter Sicherung"));
    }
    c.files.retain(|name, _| is_known_file(name));
    c.manifest.parts = normalize_parts(&c.manifest.parts);
    Ok((c, kind == Kind::Encrypted))
}

fn damaged(why: impl Into<String>) -> InspectError {
    InspectError::Format(FormatError::Damaged(why.into()))
}

/// Prüft Schema-Version, Vollständigkeit und Einstellungen. Liefert die
/// bereinigten Einstellungen, falls der Teil enthalten ist, und die Hinweise
/// zu verworfenen Ports.
fn validate(c: &Contents) -> Result<(Option<Settings>, Vec<String>), InspectError> {
    let m = &c.manifest;
    if m.schema_version > SCHEMA_VERSION {
        let version: String = m.app_version.chars().take(40).collect();
        return Err(InspectError::Other(format!(
            "Sicherung stammt aus einer neueren hamterm-Version ({version}), bitte hamterm aktualisieren"
        )));
    }
    for p in &m.parts {
        let present = match p {
            Part::Settings => c.files.contains_key(SETTINGS_FILE),
            Part::Stations | Part::Log | Part::Aprs => c.files.contains_key(DB_FILE),
            Part::Secrets => {
                c.files.contains_key(SECRETS_JSON) || c.files.contains_key(SECRETS_VAULT)
            }
            Part::StationKey => c.files.keys().any(|n| is_station_key_file(n)),
        };
        if !present {
            return Err(damaged(format!("Datei für Teil {} fehlt", part_name(*p))));
        }
    }
    if m.parts.contains(&Part::Secrets) && !c.files.contains_key(SECRETS_VAULT) {
        let json = std::str::from_utf8(&c.files[SECRETS_JSON])
            .map_err(|_| damaged("Passwortdaten ungültig"))?;
        check_secrets(json).map_err(damaged)?;
    }
    if m.parts.contains(&Part::StationKey) {
        for (_, data) in c.files.iter().filter(|(n, _)| is_station_key_file(n)) {
            crate::keys::read_key_file(data, None)
                .map_err(|_| damaged("Stationsschlüssel ungültig"))?;
        }
    }
    if m.parts.contains(&Part::Secrets) {
        if let Some(bin) = c.files.get(GROUP_KEYS_BIN) {
            crate::store::groupkeys::parse_group_keys_bin(bin).map_err(damaged)?;
        }
    }
    if !m.parts.contains(&Part::Settings) {
        return Ok((None, Vec::new()));
    }
    let text = std::str::from_utf8(&c.files[SETTINGS_FILE])
        .map_err(|_| InspectError::Other("Einstellungen in der Sicherung ungültig".into()))?;
    // Unlesbare Ports (unbekannte Art) fallen weg wie beim Laden.
    let (mut s, notes) = Settings::from_toml(text).map_err(|e| {
        InspectError::Other(format!("Einstellungen in der Sicherung ungültig: {e}"))
    })?;
    // Bereinigen wie beim Laden (`Settings::load`).
    s.ui.normalize_theme();
    s.sanitize();
    Ok((Some(s), notes))
}

/// Inhalt von `secrets.json` (Form wie `vault.dat`).
#[derive(Deserialize)]
struct SecretsFile {
    version: u32,
    secrets: BTreeMap<String, StationSecrets>,
}

/// Prüft die Passwortdaten vorab, damit `replace_all` nach dem Ersetzen der
/// Datenbank nicht an ungültigen Daten scheitert. Meldungen ohne Inhalt.
fn check_secrets(json: &str) -> Result<(), String> {
    const BAD: &str = "Passwortdaten ungültig";
    let f: SecretsFile = serde_json::from_str(json).map_err(|_| BAD.to_string())?;
    if f.version != 1 {
        return Err(BAD.into());
    }
    if f.secrets.keys().any(|c| Callsign::parse(c.trim()).is_err()) {
        return Err(BAD.into());
    }
    Ok(())
}

/// Prüft vor jeder Änderung, ob der Tresor nutzbar ist, und liefert die
/// einzuspielenden Passwörter als JSON.
fn prepare_secrets(t: &mut dyn Target, c: &Contents) -> Result<Zeroizing<String>, String> {
    let vault = match t.vault() {
        Some(v) if v.available() => v,
        _ => {
            return Err("Passwörter können auf diesem System nicht gespeichert werden – Teil Passwörter abwählen. Es wurde nichts eingespielt.".into())
        }
    };
    if let Err(e) = vault.export_all() {
        // Schlüsselbund gesperrt oder Datei vorübergehend nicht lesbar: Warten
        // hilft, Zurücksetzen würde die Passwörter vernichten.
        if crate::vault::is_transient_error(&e) {
            return Err(format!(
                "Passwörter können nicht eingespielt werden: {e} Es wurde nichts eingespielt."
            ));
        }
        return Err(format!(
            "Passwörter können nicht eingespielt werden: {e} Bitte zuerst den Tresor zurücksetzen (Einstellungen → Stationen → Tresor zurücksetzen) oder den Teil Passwörter abwählen. Es wurde nichts eingespielt."
        ));
    }
    let plain: Zeroizing<Vec<u8>> = match c.files.get(SECRETS_VAULT) {
        Some(sealed) => vault.open_local(sealed).map_err(|e| {
            format!("Passwörter der Sicherung nicht lesbar: {e}. Es wurde nichts eingespielt.")
        })?,
        None => Zeroizing::new(c.files[SECRETS_JSON].to_vec()),
    };
    let bad = || "Sicherung beschädigt: Passwortdaten ungültig".to_string();
    let json = Zeroizing::new(std::str::from_utf8(&plain).map_err(|_| bad())?.to_string());
    check_secrets(&json).map_err(|_| bad())?;
    Ok(json)
}

/// Schreibt `hamterm.db` aus der Sicherung in einen privaten Arbeitsordner
/// und ersetzt daraus die Tabellen; der Ordner wird immer gelöscht.
fn replace_db(
    t: &mut dyn Target,
    db: &[u8],
    parts: &[Part],
    work_parent: &Path,
) -> Result<(), String> {
    let work = WorkDir::create(work_parent)?;
    let file = work.path().join(DB_FILE);
    {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&file)
            .map_err(|e| format!("Zwischendatei nicht anlegbar: {e}"))?;
        f.write_all(db)
            .and_then(|_| f.sync_all())
            .map_err(|e| format!("Zwischendatei nicht schreibbar: {e}"))?;
    }
    t.store()?.restore_tables_from(&file, parts)
}
