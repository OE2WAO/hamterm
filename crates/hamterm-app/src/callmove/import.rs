//! Import prüfen: Rufzeichen-Datei lesen, die Datenbank als Kopie öffnen
//! (Migration), auf fremde Zeilen prüfen und dem Nutzer eine Vorschau geben.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, ToSql};
use serde::Serialize;
use zeroize::Zeroizing;

use super::file::{read_call_file, CallFile, CallSecrets};
use super::rows::{
    column_list, common_columns, count_call_rows, insert_rows, LOG_OF_CALL, META_OF, OWN,
};
use super::Counts;
use crate::backup::{safety_create, Target, WorkDir};
use crate::own_calls::{CallSettings, ProfileId};
use crate::settings::{validate_calls, Settings, FILE_NAME};
use crate::store::{map_err, Store};
use crate::vault::{SecretKind, StationSecrets, Vault};

const MSG_FOREIGN: &str = "Rufzeichen-Datei enthält fremde Daten";
const MSG_KEY: &str = "Stationsschlüssel in der Rufzeichen-Datei nicht lesbar";

/// Geprüfte Rufzeichen-Datei samt Arbeitskopie der Datenbank. Die Kopie liegt
/// in einem Arbeitsordner und wird beim Verwerfen samt `-wal`/`-shm` gelöscht.
pub struct Staged {
    pub file: CallFile,
    pub counts: Counts,
    /// Geöffnete Kopie (vor `_work` deklariert: wird zuerst geschlossen).
    pub store: Store,
    /// Pfad der Kopie (der Einspielschritt hängt sie an die Zieldatenbank an).
    pub(crate) path: PathBuf,
    _work: WorkDir,
}

/// Zeilen, die nicht zum Rufzeichen `call` gehören.
fn foreign_rows(conn: &Connection, call: &str) -> Result<i64, String> {
    let checks = [
        "SELECT count(*) FROM mail_messages WHERE own_call <> ?1".to_string(),
        "SELECT count(*) FROM mail_groups WHERE own_call <> ?1".to_string(),
        "SELECT count(*) FROM mail_gaps WHERE own_call <> ?1".to_string(),
        "SELECT count(*) FROM station_logins WHERE own_call <> ?1".to_string(),
        format!("SELECT count(*) FROM log WHERE NOT COALESCE({LOG_OF_CALL}, 0)"),
        "SELECT count(*) FROM log_visits WHERE log_id NOT IN (SELECT id FROM log)".to_string(),
        "SELECT count(*) FROM stations WHERE call NOT IN (SELECT call FROM station_logins)"
            .to_string(),
        format!("SELECT count(*) FROM mail_meta WHERE NOT ({META_OF})"),
    ];
    let mut n = 0;
    for sql in checks {
        let args: &[&str] = if sql.contains("?1") { &[call] } else { &[] };
        let c: i64 = conn
            .query_row(&sql, rusqlite::params_from_iter(args), |r| r.get(0))
            .map_err(map_err)?;
        n += c;
    }
    Ok(n)
}

/// Liest die Rufzeichen-Datei, legt die Datenbank als Kopie in einem
/// Arbeitsordner unter `work_dir` an und prüft sie.
pub fn stage(data: &[u8], password: &str, work_dir: &Path) -> Result<Staged, String> {
    let file = read_call_file(data, password).map_err(|e| e.to_string())?;
    crate::keys::validate_stored(
        file.secrets.station_key.as_deref(),
        file.secrets.station_key_old.as_deref(),
    )
    .map_err(|_| MSG_KEY.to_string())?;
    // Reihenfolge: erst Arbeitsordner, dann Store (wird zuerst geschlossen).
    let work = WorkDir::create(work_dir)?;
    let path = work.path().join("data.sqlite");
    std::fs::write(&path, file.db.as_slice())
        .map_err(|e| format!("Arbeitskopie nicht schreibbar: {e}"))?;
    let store = Store::open(&path)?;
    // Das Öffnen setzt diesen globalen Merker selbst; er wird nie übernommen.
    store
        .conn
        .execute("DELETE FROM mail_meta WHERE key = 'board_rids_bare'", [])
        .map_err(map_err)?;
    if foreign_rows(&store.conn, &file.call)? != 0 {
        return Err(MSG_FOREIGN.into());
    }
    let mut counts = count_call_rows(&store.conn, &file.call)?;
    counts.station_key = file.secrets.station_key.is_some();
    Ok(Staged {
        file,
        counts,
        store,
        path,
        _work: work,
    })
}

/// Vorschau für den Dialog „Rufzeichen einspielen“.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ImportPreview {
    pub call: String,
    pub created: String,
    pub app_version: String,
    pub incoming: Counts,
    /// Bestand am Ziel, wenn das Rufzeichen dort schon eingerichtet ist.
    pub existing: Option<Counts>,
}

/// Vergleicht die Datei mit dem Bestand am Ziel.
pub fn preview(t: &mut dyn Target, staged: &Staged) -> Result<ImportPreview, String> {
    let call = &staged.file.call;
    let known = Settings::load(t.settings_dir()).call_entry(call).is_some();
    let existing = if known {
        let mut c = count_call_rows(&t.store()?.conn, call)?;
        c.station_key = t
            .vault()
            .filter(|v| v.available())
            .and_then(|v| v.get(call, SecretKind::StationKey).ok())
            .flatten()
            .is_some();
        t.release_vault();
        Some(c)
    } else {
        None
    };
    Ok(ImportPreview {
        call: call.clone(),
        created: staged.file.created.clone(),
        app_version: staged.file.app_version.clone(),
        incoming: staged.counts.clone(),
        existing,
    })
}

/// Ergebnis von [`apply`].
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ImportReport {
    pub call: String,
    /// Das Rufzeichen war am Ziel schon eingerichtet und wurde ersetzt.
    pub replaced: bool,
    /// Zahlen aus der Datei.
    pub counts: Counts,
    /// Pfad der Sicherung vor dem Einspielen.
    pub safety: String,
    /// Mindestens eine Unterkonfiguration des Rufzeichens hat keinen Port.
    pub needs_ports: bool,
    /// Hinweise (z. B. Einstellungen gespeichert, aber nicht übernommen).
    pub notes: Vec<String>,
}

const MSG_INVALID: &str = "Rufzeichen-Datei ungültig";
const MSG_RADIO_PORT: &str =
    "Mail über Funk: Port in Optionen › Mail › Mailboxen prüfen, sobald Ports zugeordnet sind.";
const MSG_VAULT: &str = "Passwortspeicher nicht verfügbar, Import abgebrochen";
/// Name, unter dem die Arbeitskopie an die Zieldatenbank angehängt wird.
const SRC: &str = "callmove_src";
/// Zuordnung alte → neue Protokoll-ID (temporäre Tabelle).
const LOGMAP: &str = "callmove_logmap";

/// Trigger oder Sichten in der Datei: nie anhängen.
fn reject_schema_objects(conn: &Connection) -> Result<(), String> {
    let n: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type IN ('trigger', 'view')",
            [],
            |r| r.get(0),
        )
        .map_err(map_err)?;
    if n != 0 {
        return Err(MSG_INVALID.into());
    }
    Ok(())
}

/// Kleinste Profil-ID > 0, die nicht in `used` steht.
fn fresh_id(used: &HashSet<ProfileId>) -> Result<ProfileId, String> {
    (1..=ProfileId::MAX)
        .find(|i| !used.contains(i))
        .ok_or_else(|| "Keine freie Kennung für eine Unterkonfiguration".to_string())
}

/// Einstellungen nach dem Import: Rufzeichen anhängen oder ersetzen.
/// Liefert die neuen Einstellungen, ob ersetzt wurde, und Hinweise.
fn merge_settings(
    mut s: Settings,
    incoming: &CallSettings,
) -> Result<(Settings, bool, Vec<String>), String> {
    let call = incoming.call.clone();
    let had_default = s.default_profile().is_some();
    let default_owner = s
        .profile(s.station.default_profile)
        .map(|(c, _)| c.call.clone());
    let pos = s
        .calls
        .iter()
        .position(|c| c.call.trim().eq_ignore_ascii_case(&call));
    let old = pos.map(|i| s.calls[i].clone());
    // Alle am Ziel vergebenen Kennungen (auch die des bisherigen Eintrags).
    let mut used: HashSet<ProfileId> = s
        .calls
        .iter()
        .flat_map(|c| c.profiles.iter().map(|p| p.id))
        .collect();
    let mut kept = HashSet::new();
    let mut entry = incoming.clone();
    entry.call = call.clone();
    for p in &mut entry.profiles {
        p.ports.clear();
        let same = old
            .as_ref()
            .and_then(|o| o.profiles.iter().find(|q| q.id == p.id));
        match same {
            // Gehört am Ziel schon zu diesem Rufzeichen: Kennung und Ports bleiben.
            Some(q) if kept.insert(p.id) => p.ports = q.ports.clone(),
            _ => {
                let id = fresh_id(&used)?;
                used.insert(id);
                p.id = id;
            }
        }
    }
    // Port-Kennungen gelten nur am Quellrechner: Mail über Funk behält
    // den Port des Ziels (neu: erster Port, siehe `sanitize`).
    entry.mail.radio.port = old.as_ref().map(|o| o.mail.radio.port).unwrap_or(0);
    let first = entry.profiles.first().map(|p| p.id);
    match pos {
        Some(i) => s.calls[i] = entry,
        None => s.calls.push(entry),
    }
    let default_gone = s.profile(s.station.default_profile).is_none();
    if !had_default || (default_owner.as_deref() == Some(call.as_str()) && default_gone) {
        if let Some(f) = first {
            s.station.default_profile = f;
        }
    }
    s.drop_unknown_profile_ports();
    let notes = s.sanitize();
    validate_calls(&s.calls)?;
    Ok((s, pos.is_some(), notes))
}

/// Löscht die Zeilen des Rufzeichens am Ziel und fügt die der angehängten
/// Datei ein. Läuft in der offenen Schreibtransaktion.
fn replace_rows(c: &Connection, call: &str) -> Result<(), String> {
    let p: &[&dyn ToSql] = &[&call];
    let exec = |sql: &str| c.execute(sql, p).map(|_| ()).map_err(map_err);
    for table in [
        "mail_messages",
        "mail_groups",
        "mail_gaps",
        "station_logins",
    ] {
        exec(&format!("DELETE FROM main.\"{table}\" WHERE {OWN}"))?;
    }
    exec(&format!("DELETE FROM main.mail_meta WHERE {META_OF}"))?;
    exec(&format!(
        "DELETE FROM main.log_visits WHERE log_id IN (SELECT id FROM main.log WHERE {LOG_OF_CALL})"
    ))?;
    exec(&format!("DELETE FROM main.log WHERE {LOG_OF_CALL}"))?;

    // Mails mit neuen IDs (keine Verweise zwischen den Mail-Tabellen).
    insert_rows(c, "INSERT", SRC, "main", "mail_messages", &["id"], OWN, p)?;
    for table in ["mail_groups", "mail_gaps", "station_logins"] {
        insert_rows(c, "INSERT", SRC, "main", table, &[], OWN, p)?;
    }
    insert_rows(c, "INSERT", SRC, "main", "mail_meta", &[], META_OF, p)?;
    // Kontakte: nur fehlende, Port-Kennung gilt nur am Quellrechner.
    insert_rows(
        c,
        "INSERT OR IGNORE",
        SRC,
        "main",
        "stations",
        &["preferred_port"],
        &format!("call IN (SELECT call FROM {SRC}.station_logins WHERE {OWN})"),
        p,
    )?;

    // Protokoll mit neuen IDs, Besuche mit umgeschriebener `log_id`.
    c.execute_batch(&format!(
        "DROP TABLE IF EXISTS temp.{LOGMAP};
         CREATE TEMP TABLE {LOGMAP} (old_id INTEGER PRIMARY KEY, new_id INTEGER NOT NULL);"
    ))
    .map_err(map_err)?;
    let cols = common_columns(c, SRC, "main", "log", &["id"])?;
    let list = column_list(&cols, "");
    let ids: Vec<i64> = {
        let mut st = c
            .prepare(&format!(
                "SELECT id FROM {SRC}.log WHERE {LOG_OF_CALL} ORDER BY id"
            ))
            .map_err(map_err)?;
        let rows = st.query_map(p, |r| r.get(0)).map_err(map_err)?;
        rows.collect::<Result<_, _>>().map_err(map_err)?
    };
    {
        let mut ins = c
            .prepare(&format!(
                "INSERT INTO main.log ({list}) SELECT {list} FROM {SRC}.log WHERE id = ?1"
            ))
            .map_err(map_err)?;
        let mut map = c
            .prepare(&format!(
                "INSERT INTO temp.{LOGMAP} (old_id, new_id) VALUES (?1, ?2)"
            ))
            .map_err(map_err)?;
        for id in ids {
            ins.execute([id]).map_err(map_err)?;
            map.execute([id, c.last_insert_rowid()]).map_err(map_err)?;
        }
    }
    let cols = common_columns(c, SRC, "main", "log_visits", &[])?;
    let select = cols
        .iter()
        .map(|n| {
            if n == "log_id" {
                "m.new_id".to_string()
            } else {
                format!("v.\"{n}\"")
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    c.execute_batch(&format!(
        "INSERT INTO main.log_visits ({}) SELECT {select} FROM {SRC}.log_visits v \
         JOIN temp.{LOGMAP} m ON m.old_id = v.log_id;
         DROP TABLE temp.{LOGMAP};",
        column_list(&cols, "")
    ))
    .map_err(map_err)
}

/// Ein Tresorwert vor dem Überschreiben (zum Zurücksetzen).
enum Undo {
    Secret {
        call: String,
        kind: SecretKind,
        prev: Option<Zeroizing<String>>,
    },
    Login {
        remote: String,
        kind: SecretKind,
        prev: Option<Zeroizing<String>>,
    },
}

/// Setzt einen Wert (nur wenn er sich ändert) und merkt den alten.
fn set_secret(
    v: &mut Vault,
    undo: &mut Vec<Undo>,
    call: &str,
    kind: SecretKind,
    value: Option<&str>,
) -> Result<(), String> {
    let prev = v.get(call, kind)?;
    let value = value.filter(|s| !s.is_empty());
    if prev.as_deref().map(String::as_str) == value {
        return Ok(());
    }
    v.set(call, kind, value)?;
    undo.push(Undo::Secret {
        call: call.to_string(),
        kind,
        prev,
    });
    Ok(())
}

/// Schreibt die Geheimnisse des Rufzeichens `call` in den Tresor.
/// `mail_shared`: ein anderes Rufzeichen am Ziel nutzt denselben
/// Mail-Benutzer; dessen Passwort bleibt dann unverändert.
fn write_vault(
    v: &mut Vault,
    undo: &mut Vec<Undo>,
    call: &str,
    secrets: &CallSecrets,
    mail_user: &str,
    mail_shared: bool,
) -> Result<(), String> {
    // Stationsschlüssel: nie einen verlieren, kein Vorgänger wird wieder aktiv.
    let mut current = StationSecrets::default();
    current.station_key = v.get(call, SecretKind::StationKey)?.map(|s| s.to_string());
    current.station_key_old = v
        .get(call, SecretKind::StationKeyOld)?
        .map(|s| s.to_string());
    let mut incoming = StationSecrets::default();
    incoming.station_key = secrets.station_key.clone();
    incoming.station_key_old = secrets.station_key_old.clone();
    crate::keys::carry_over(&current, &mut incoming);
    // Erst die Liste, dann der aktive (wie beim Schlüsselwechsel).
    set_secret(
        v,
        undo,
        call,
        SecretKind::StationKeyOld,
        incoming.station_key_old.as_deref(),
    )?;
    set_secret(
        v,
        undo,
        call,
        SecretKind::StationKey,
        incoming.station_key.as_deref(),
    )?;

    // Mail-Passwort des Mail-Benutzers (fehlt es in der Datei: entfernen).
    if !mail_user.is_empty() && !mail_shared {
        let pw = secrets
            .mail_password
            .as_deref()
            .filter(|_| secrets.mail_user.trim().eq_ignore_ascii_case(mail_user));
        match v.get(mail_user, SecretKind::Mail) {
            // Benutzer ohne Rufzeichen-Form: kein Passwort im Tresor ablegbar.
            Err(e) if e.starts_with("Ungültiges Rufzeichen") => {}
            Err(e) => return Err(e),
            Ok(_) => set_secret(v, undo, mail_user, SecretKind::Mail, pw)?,
        }
    }

    // Winlink-Passwort des Rufzeichens (fehlt es in der Datei: entfernen).
    set_secret(
        v,
        undo,
        call,
        SecretKind::Winlink,
        secrets.winlink_password.as_deref(),
    )?;

    // Anmeldungen: logins[call] aller Gegenstellen wie in der Datei.
    let current = v.logins_of(call)?;
    let remotes: BTreeSet<&String> = current.keys().chain(secrets.logins.keys()).collect();
    for remote in remotes {
        let cur = current.get(remote);
        let new = secrets.logins.get(remote);
        for kind in [SecretKind::Login, SecretKind::Sysop] {
            let prev = cur.and_then(|l| match kind {
                SecretKind::Login => l.login.as_deref(),
                _ => l.sysop.as_deref(),
            });
            let next = new
                .and_then(|l| match kind {
                    SecretKind::Login => l.login.as_deref(),
                    _ => l.sysop.as_deref(),
                })
                .filter(|s| !s.is_empty());
            if prev == next {
                continue;
            }
            v.set_login(remote, call, kind, next)?;
            undo.push(Undo::Login {
                remote: remote.clone(),
                kind,
                prev: prev.map(|s| Zeroizing::new(s.to_string())),
            });
        }
    }
    Ok(())
}

/// Setzt die gemerkten Tresorwerte zurück (rückwärts). Liefert Fehler.
fn undo_vault(v: &mut Vault, undo: Vec<Undo>, call: &str) -> Vec<String> {
    let mut errors = Vec::new();
    for u in undo.into_iter().rev() {
        let r = match &u {
            Undo::Secret { call, kind, prev } => {
                v.set(call, *kind, prev.as_deref().map(|s| s.as_str()))
            }
            Undo::Login { remote, kind, prev } => {
                v.set_login(remote, call, *kind, prev.as_deref().map(|s| s.as_str()))
            }
        };
        if let Err(e) = r {
            errors.push(e);
        }
    }
    errors
}

/// Ob die Datei Geheimnisse enthält.
fn has_secrets(s: &CallSecrets) -> bool {
    s.station_key.is_some()
        || s.station_key_old.is_some()
        || s.mail_password.is_some()
        || s.winlink_password.is_some()
        || !s.logins.is_empty()
}

/// Stand der Schritte 3–5 (für das Zurücknehmen).
#[derive(Default)]
struct Progress {
    undo: Vec<Undo>,
    settings_written: bool,
}

/// Schritte 3–6 bis zum Commit: Datenbank, Tresor, `settings.toml`.
fn write_all(
    t: &mut dyn Target,
    staged: &Staged,
    new: &Settings,
    progress: &mut Progress,
) -> Result<(), String> {
    let call = staged.file.call.as_str();
    t.store()?
        .conn
        .execute_batch("BEGIN IMMEDIATE")
        .map_err(map_err)?;
    replace_rows(&t.store()?.conn, call)?;

    let mail_user = new
        .call_entry(call)
        .map(|e| e.mail.user.trim().to_string())
        .unwrap_or_default();
    let mail_shared = !mail_user.is_empty()
        && new.calls.iter().any(|c| {
            !c.call.trim().eq_ignore_ascii_case(call)
                && c.mail.user.trim().eq_ignore_ascii_case(&mail_user)
        });
    let vault = match t.vault().filter(|v| v.available()) {
        Some(v) => write_vault(
            v,
            &mut progress.undo,
            call,
            &staged.file.secrets,
            &mail_user,
            mail_shared,
        ),
        // Ohne Tresor gibt es am Ziel keine Geheimnisse zu ersetzen.
        None if !has_secrets(&staged.file.secrets) => Ok(()),
        None => Err(MSG_VAULT.to_string()),
    };
    t.release_vault();
    vault?;

    new.save(t.settings_dir())
        .map_err(|e| format!("Einstellungen nicht speicherbar: {e}"))?;
    progress.settings_written = true;

    t.store()?.conn.execute_batch("COMMIT").map_err(map_err)
}

/// Übernimmt die geprüfte Rufzeichen-Datei: neues Rufzeichen anlegen oder
/// vorhandenes ersetzen. Alles oder nichts: bei einem Fehler bleiben
/// Datenbank, Tresor und `settings.toml` wie vorher. Vorher entsteht eine
/// Sicherung vor dem Einspielen in `safety_dir`.
pub fn apply(
    t: &mut dyn Target,
    staged: Staged,
    safety_dir: &Path,
) -> Result<ImportReport, String> {
    reject_schema_objects(&staged.store.conn)?;
    let call = staged.file.call.clone();
    let src = staged
        .path
        .to_str()
        .ok_or_else(|| "Pfad ist kein gültiger Text".to_string())?
        .to_string();

    // 1. Sicherung vor dem Einspielen.
    let safety = safety_create(t, safety_dir, None)?;

    // 2. Neue Einstellungen (die bisherige Datei bleibt für das Zurücknehmen).
    let settings_path = t.settings_dir().join(FILE_NAME);
    let prev_settings = match std::fs::read(&settings_path) {
        Ok(b) => {
            Settings::from_toml(&String::from_utf8_lossy(&b))
                .map_err(|e| format!("Einstellungen nicht lesbar: {e}"))?;
            Some(b)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("Einstellungen nicht lesbar: {e}")),
    };
    let current = Settings::load(t.settings_dir());
    let (new, replaced, notes) = merge_settings(current, &staged.file.settings)?;
    let needs_ports = new
        .call_entry(&call)
        .is_some_and(|e| e.profiles.iter().any(|p| p.ports.is_empty()));
    let mut notes = notes;
    if !replaced && new.call_entry(&call).is_some_and(|e| e.mail.radio.enabled) {
        notes.push(MSG_RADIO_PORT.into());
    }

    // 3.–6. Angehängte Arbeitskopie; DETACH in jedem Fall.
    t.store()?
        .conn
        .execute(&format!("ATTACH DATABASE ?1 AS {SRC}"), [&src])
        .map_err(map_err)?;
    let mut progress = Progress::default();
    let result = write_all(t, &staged, &new, &mut progress);
    let result = match result {
        Ok(()) => Ok(()),
        Err(e) => {
            let mut problems = Vec::new();
            if let Ok(store) = t.store() {
                if !store.conn.is_autocommit() {
                    if let Err(e) = store.conn.execute_batch("ROLLBACK") {
                        problems.push(map_err(e));
                    }
                }
            }
            if !progress.undo.is_empty() {
                match t.vault() {
                    Some(v) => {
                        problems.extend(undo_vault(v, std::mem::take(&mut progress.undo), &call))
                    }
                    None => problems.push("Passwortspeicher nicht erreichbar".into()),
                }
                t.release_vault();
            }
            if progress.settings_written {
                let r = match &prev_settings {
                    Some(b) => std::fs::write(&settings_path, b),
                    None => std::fs::remove_file(&settings_path),
                };
                if let Err(e) = r {
                    problems.push(format!("Einstellungen: {e}"));
                }
            }
            if problems.is_empty() {
                Err(e)
            } else {
                tracing::warn!("Rufzeichen-Import nicht vollständig zurückgenommen: {problems:?}");
                Err(format!(
                    "{e}. Nicht alles ließ sich zurücknehmen, bitte die Sicherung vor dem Einspielen einspielen: {}",
                    safety.display()
                ))
            }
        }
    };
    let detach = t.store().and_then(|s| {
        s.conn
            .execute_batch(&format!("DETACH DATABASE {SRC}"))
            .map_err(map_err)
    });
    result?;
    if let Err(e) = detach {
        notes.push(format!("Arbeitskopie nicht gelöst: {e}"));
    }

    // Übernehmen wie nach „Einstellungen speichern“; die Daten bleiben.
    if let Err(e) = t.apply_settings(new) {
        notes.push(format!(
            "Einstellungen gespeichert, aber nicht übernommen: {e}"
        ));
    }
    Ok(ImportReport {
        call,
        replaced,
        counts: staged.counts.clone(),
        safety: safety.to_string_lossy().into_owned(),
        needs_ports,
        notes,
    })
}
