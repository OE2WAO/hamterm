//! Export: Daten eines Rufzeichens sammeln und als Rufzeichen-Datei schreiben.

use std::collections::BTreeMap;
use std::path::Path;

use hamterm_ax25::Callsign;
use zeroize::Zeroizing;

use super::file::{write_call_file, CallFile, CallSecrets, LoginSecret};
use super::rows::copy_call_rows;
use super::Counts;
use crate::backup::format::MAX_ENTRY;
use crate::backup::{Target, WorkDir};
use crate::settings::Settings;
use crate::store::Store;
use crate::vault::{SecretKind, Vault};

const MSG_VAULT: &str = "Passwortspeicher nicht lesbar, Export abgebrochen";
const MSG_TOO_BIG: &str = "Zu viele Daten für eine Rufzeichen-Datei (über 512 MB)";

/// Passwörter und Schlüssel des Rufzeichens aus dem Tresor.
fn collect_secrets(
    vault: &mut Vault,
    call: &str,
    mail_user: &str,
) -> Result<(CallSecrets, bool), String> {
    let get = |v: &mut Vault, c: &str, k| {
        v.get(c, k)
            .map(|o| o.map(|s| s.to_string()))
            .map_err(|_| MSG_VAULT.to_string())
    };
    let station_key = get(vault, call, SecretKind::StationKey)?;
    let station_key_old = get(vault, call, SecretKind::StationKeyOld)?;
    let winlink_password = get(vault, call, SecretKind::Winlink)?;
    let mail_password = if mail_user.is_empty() {
        None
    } else {
        match vault.get(mail_user, SecretKind::Mail) {
            Ok(o) => o.map(|s| s.to_string()),
            // Benutzer ohne Rufzeichen-Form: kein Passwort im Tresor ablegbar.
            Err(e) if e.starts_with("Ungültiges Rufzeichen") => None,
            Err(_) => return Err(MSG_VAULT.into()),
        }
    };
    let logins: BTreeMap<String, LoginSecret> = vault
        .logins_of(call)
        .map_err(|_| MSG_VAULT.to_string())?
        .into_iter()
        .map(|(remote, l)| {
            (
                remote,
                LoginSecret {
                    login: l.login.clone(),
                    sysop: l.sysop.clone(),
                },
            )
        })
        .collect();
    let has_key = station_key.is_some();
    Ok((
        CallSecrets {
            station_key,
            station_key_old,
            mail_user: mail_user.to_string(),
            mail_password,
            winlink_password,
            logins,
        },
        has_key,
    ))
}

/// Baut die Datenbank mit den Zeilen des Rufzeichens in `work` und liest sie.
fn build_db(
    store: &Store,
    work: &Path,
    call: &str,
) -> Result<(Zeroizing<Vec<u8>>, Counts), String> {
    let path = work.join("data.sqlite");
    // Schema anlegen; die Verbindung schließen, bevor `ATTACH` die Datei öffnet.
    // Die Anlage setzt eigene globale Merker in mail_meta: nicht übernehmen.
    let fresh = Store::open(&path)?;
    fresh
        .conn
        .execute("DELETE FROM mail_meta", [])
        .map_err(crate::store::map_err)?;
    drop(fresh);
    let counts = copy_call_rows(&store.conn, &path, call)?;
    // Eine einzelne Datei ohne WAL-Reste.
    {
        let c = rusqlite::Connection::open(&path).map_err(crate::store::map_err)?;
        c.query_row("PRAGMA journal_mode = DELETE", [], |_| Ok(()))
            .map_err(crate::store::map_err)?;
        c.execute_batch("VACUUM").map_err(crate::store::map_err)?;
    }
    let len = std::fs::metadata(&path)
        .map_err(|e| format!("Daten nicht lesbar: {e}"))?
        .len();
    if len > MAX_ENTRY {
        return Err(MSG_TOO_BIG.into());
    }
    let db = std::fs::read(&path).map_err(|e| format!("Daten nicht lesbar: {e}"))?;
    Ok((Zeroizing::new(db), counts))
}

/// Sammelt alle Daten des Rufzeichens `call` (muss in den gespeicherten
/// Einstellungen stehen) und liefert den Inhalt der Rufzeichen-Datei, mit
/// `password` geschützt, samt Zählern. Zwischendateien entstehen in einem
/// Arbeitsordner unter `work_dir` und sind danach immer gelöscht.
pub fn export_call(
    t: &mut dyn Target,
    call: &str,
    password: &str,
    work_dir: &Path,
) -> Result<(Vec<u8>, Counts), String> {
    let (file, counts) = collect_call(t, call, password, work_dir)?;
    let bytes = write_call_file(&file, password)?;
    Ok((bytes, counts))
}

/// Wie [`export_call`], aber ohne den (langsamen) Passwortschutz: liefert
/// den Inhalt als [`CallFile`]. So kann der Aufrufer das Ziel (Datenbank,
/// Tresor) freigeben, bevor [`write_call_file`] schützt und packt.
pub fn collect_call(
    t: &mut dyn Target,
    call: &str,
    password: &str,
    work_dir: &Path,
) -> Result<(CallFile, Counts), String> {
    crate::keys::check_password(password)?;
    let parsed = Callsign::parse(call.trim()).map_err(|e| format!("Rufzeichen ungültig ({e})"))?;
    if parsed.ssid != 0 || call.contains('-') {
        return Err("Rufzeichen darf keine SSID enthalten".into());
    }
    let call = parsed.call;
    let settings = Settings::load(t.settings_dir());
    let entry = settings
        .call_entry(&call)
        .ok_or_else(|| format!("Rufzeichen {call} steht nicht in den Einstellungen"))?
        .clone();

    let secrets = match t.vault().filter(|v| v.available()) {
        Some(v) => collect_secrets(v, &call, entry.mail.user.trim()),
        None => Err(MSG_VAULT.to_string()),
    };
    t.release_vault();
    let (secrets, has_key) = secrets?;

    t.flush_journal()?;
    let store = t.store()?;
    let schema_version = store.schema_version()?;
    let work = WorkDir::create(work_dir)?;
    let (db, mut counts) = build_db(store, work.path(), &call)?;
    counts.station_key = has_key;

    let file = CallFile {
        call,
        app_version: t.app_version().to_string(),
        created: t.now().to_rfc3339(),
        schema_version,
        settings: entry,
        secrets,
        db,
    };
    Ok((file, counts))
}
