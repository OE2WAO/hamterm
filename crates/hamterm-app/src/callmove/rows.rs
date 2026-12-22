//! Zeilen eines Rufzeichens zwischen Datenbanken kopieren (per `ATTACH`,
//! mit ausdrücklichen Spaltennamen).

use std::path::Path;

use rusqlite::{Connection, ToSql};

use super::Counts;
use crate::store::map_err;

/// Name, unter dem die Zieldatei angehängt wird.
const DST: &str = "callmove_dst";

/// Spaltennamen der Tabelle `table` im Schema `schema`.
fn columns(conn: &Connection, schema: &str, table: &str) -> Result<Vec<String>, String> {
    let mut st = conn
        .prepare(&format!("PRAGMA \"{schema}\".table_info(\"{table}\")"))
        .map_err(map_err)?;
    let rows = st
        .query_map([], |r| r.get::<_, String>(1))
        .map_err(map_err)?;
    rows.collect::<Result<_, _>>().map_err(map_err)
}

/// Gemeinsame Spalten von `from_schema.table` und `to_schema.table` (in der
/// Reihenfolge der Quelle), ohne die Spalten in `skip`.
pub(crate) fn common_columns(
    conn: &Connection,
    from_schema: &str,
    to_schema: &str,
    table: &str,
    skip: &[&str],
) -> Result<Vec<String>, String> {
    let to = columns(conn, to_schema, table)?;
    let list: Vec<String> = columns(conn, from_schema, table)?
        .into_iter()
        .filter(|c| to.contains(c) && !skip.contains(&c.as_str()))
        .collect();
    if list.is_empty() {
        return Err(format!(
            "Tabelle {table} fehlt oder hat keine passenden Spalten"
        ));
    }
    Ok(list)
}

/// Spaltenliste für SQL (`"a", "b"`), optional mit Tabellen-Alias.
pub(crate) fn column_list(cols: &[String], alias: &str) -> String {
    cols.iter()
        .map(|c| {
            if alias.is_empty() {
                format!("\"{c}\"")
            } else {
                format!("{alias}.\"{c}\"")
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Wie [`copy_rows`], mit eigenem Befehl (`INSERT` oder `INSERT OR IGNORE`)
/// und ohne die Spalten in `skip` (sie bekommen am Ziel ihren Vorgabewert,
/// z. B. eine neue `id`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn insert_rows(
    conn: &Connection,
    verb: &str,
    from_schema: &str,
    to_schema: &str,
    table: &str,
    skip: &[&str],
    where_sql: &str,
    params: &[&dyn ToSql],
) -> Result<usize, String> {
    let list = column_list(
        &common_columns(conn, from_schema, to_schema, table, skip)?,
        "",
    );
    conn.execute(
        &format!(
            "{verb} INTO \"{to_schema}\".\"{table}\" ({list})              SELECT {list} FROM \"{from_schema}\".\"{table}\" WHERE {where_sql}"
        ),
        params,
    )
    .map_err(map_err)
}

/// Kopiert die Zeilen von `from_schema.table`, die `where_sql` erfüllen, nach
/// `to_schema.table`. Die Spalten ergeben sich aus der Schnittmenge beider
/// Seiten und werden beim Namen genannt: eine ältere (angehängte) Spalten-
/// Reihenfolge ändert nichts. `where_sql` darf die Parameter `?1…` nutzen.
/// Liefert die Zahl der kopierten Zeilen.
pub(crate) fn copy_rows(
    conn: &Connection,
    from_schema: &str,
    to_schema: &str,
    table: &str,
    where_sql: &str,
    params: &[&dyn ToSql],
) -> Result<usize, String> {
    insert_rows(
        conn,
        "INSERT",
        from_schema,
        to_schema,
        table,
        &[],
        where_sql,
        params,
    )
}

/// Bedingung: Zeile der Tabelle `log` gehört zum Grundrufzeichen `?1`
/// (genau oder mit SSID, kein Präfix-Treffer).
pub(crate) const LOG_OF_CALL: &str = "local = ?1 OR local LIKE ?1 || '-%'";

/// Bedingungen je Tabelle (Parameter ?1 = Grundrufzeichen).
pub(crate) const OWN: &str = "own_call = ?1";
const CONTACTS_OF: &str = "call IN (SELECT call FROM main.station_logins WHERE own_call = ?1)";
pub(crate) const META_OF: &str = "substr(key, -(length(?1) + 1)) = ':' || ?1";

/// Zählt die Zeilen des Rufzeichens call in conn (Tabellen main):
/// dieselben Bedingungen wie beim Kopieren. station_key bleibt alse.
pub(crate) fn count_call_rows(conn: &Connection, call: &str) -> Result<Counts, String> {
    let n = |table: &str, cond: &str| -> Result<usize, String> {
        conn.query_row(
            &format!("SELECT count(*) FROM main.\"{table}\" WHERE {cond}"),
            [call],
            |r| r.get::<_, i64>(0),
        )
        .map(|n| usize::try_from(n).unwrap_or(0))
        .map_err(map_err)
    };
    Ok(Counts {
        contacts: n("stations", CONTACTS_OF)?,
        logins: n("station_logins", OWN)?,
        log: n("log", LOG_OF_CALL)?,
        mails: n("mail_messages", OWN)?,
        boards: n("mail_groups", OWN)?,
        station_key: false,
    })
}

/// Kopiert alle Zeilen des Rufzeichens `call` (Grundrufzeichen, Großschreibung)
/// aus `src` in die Datenbank `dst_path` (vorher mit `Store::open` angelegt,
/// aktuelles Schema). Kontakte nur mit Anmeldung als `call`; `log`-IDs und
/// Mail-IDs bleiben erhalten.
pub(crate) fn copy_call_rows(
    src: &Connection,
    dst_path: &Path,
    call: &str,
) -> Result<Counts, String> {
    let dst = dst_path
        .to_str()
        .ok_or_else(|| "Pfad ist kein gültiger Text".to_string())?;
    src.execute(&format!("ATTACH DATABASE ?1 AS {DST}"), [dst])
        .map_err(map_err)?;
    let result = (|| -> Result<Counts, String> {
        let tx = src.unchecked_transaction().map_err(map_err)?;
        let p: &[&dyn ToSql] = &[&call];
        let own = OWN;
        let counts = Counts {
            contacts: copy_rows(src, "main", DST, "stations", CONTACTS_OF, p)?,
            logins: copy_rows(src, "main", DST, "station_logins", own, p)?,
            log: copy_rows(src, "main", DST, "log", LOG_OF_CALL, p)?,
            mails: copy_rows(src, "main", DST, "mail_messages", own, p)?,
            boards: copy_rows(src, "main", DST, "mail_groups", own, p)?,
            station_key: false,
        };
        copy_rows(
            src,
            "main",
            DST,
            "log_visits",
            &format!("log_id IN (SELECT id FROM main.log WHERE {LOG_OF_CALL})"),
            p,
        )?;
        copy_rows(src, "main", DST, "mail_gaps", own, p)?;
        copy_rows(src, "main", DST, "mail_meta", META_OF, p)?;
        tx.commit().map_err(map_err)?;
        Ok(counts)
    })();
    let detach = src
        .execute_batch(&format!("DETACH DATABASE {DST}"))
        .map_err(map_err);
    let counts = result?;
    detach?;
    Ok(counts)
}
