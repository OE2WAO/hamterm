//! Mail-Spiegel: persönliche Mails, Gesendet/Postausgang und Rubriken
//! (Schema-Version 3, Spalte `account` ab Version 4). Nicht Teil des Backups.

use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use super::{map_err, Store};

/// Mails; `own_call` ist das eigene Grundrufzeichen, dem die Zeile gehört
/// (`''` = noch nicht zugeordnet, siehe [`Store::migrate_mail_to`]),
/// `account` das Konto ([`MailAccount`]: `prbox` oder `winlink`).
const MESSAGES: &str = "CREATE TABLE IF NOT EXISTS mail_messages (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    own_call TEXT NOT NULL DEFAULT '',
    account TEXT NOT NULL DEFAULT 'prbox',
    folder TEXT NOT NULL,
    board TEXT NOT NULL DEFAULT '',
    remote_id TEXT NOT NULL,
    article_no INTEGER,
    from_addr TEXT NOT NULL DEFAULT '',
    to_addr TEXT NOT NULL DEFAULT '',
    subject TEXT NOT NULL DEFAULT '',
    date_ms INTEGER,
    size INTEGER NOT NULL DEFAULT 0,
    lines INTEGER NOT NULL DEFAULT 0,
    body TEXT,
    raw_headers TEXT NOT NULL DEFAULT '',
    unread INTEGER NOT NULL DEFAULT 0,
    deleted INTEGER NOT NULL DEFAULT 0,
    delete_pending INTEGER NOT NULL DEFAULT 0,
    gone INTEGER NOT NULL DEFAULT 0,
    error TEXT,
    created_ms INTEGER NOT NULL,
    held INTEGER NOT NULL DEFAULT 0,
    raw_body BLOB,
    encrypted INTEGER NOT NULL DEFAULT 0,
    fetch_pending INTEGER NOT NULL DEFAULT 0,
    radio_no INTEGER,
    draft TEXT,
    UNIQUE (own_call, account, folder, board, remote_id)
);";
const GROUPS: &str = "CREATE TABLE IF NOT EXISTS mail_groups (
    own_call TEXT NOT NULL DEFAULT '',
    name TEXT NOT NULL,
    subscribed INTEGER NOT NULL DEFAULT 0,
    since_ms INTEGER NOT NULL DEFAULT 0,
    max_age_days INTEGER NOT NULL DEFAULT 30,
    last_article INTEGER NOT NULL DEFAULT 0,
    article_count INTEGER NOT NULL DEFAULT 0,
    description TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (own_call, name)
);";
const GAPS: &str = "CREATE TABLE IF NOT EXISTS mail_gaps (
    own_call TEXT NOT NULL DEFAULT '',
    board TEXT NOT NULL,
    lo INTEGER NOT NULL,
    hi INTEGER NOT NULL,
    want INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (own_call, board, lo)
);";

/// Anweisungen des Mail-Spiegels (alle `IF NOT EXISTS`, wiederholbar). Der
/// Index braucht `own_call`: alte Tabellen baut vorher [`add_own_call`] um.
pub(super) const SCHEMA: &[&str] = &[
    MESSAGES,
    GROUPS,
    "CREATE TABLE IF NOT EXISTS mail_meta (
    key TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL
);",
    GAPS,
    "CREATE INDEX IF NOT EXISTS mail_messages_call ON mail_messages \
     (own_call, folder, board, deleted);",
];

/// Tabellen mit Spalte `own_call` und ihre Anlage-Anweisung.
pub(super) const CALL_TABLES: &[(&str, &str)] = &[
    ("mail_messages", MESSAGES),
    ("mail_groups", GROUPS),
    ("mail_gaps", GAPS),
];

/// Baut Tabellen ohne `own_call` (bis 0.8.0) mit dem erweiterten Schlüssel
/// neu (alle Zeilen mit `own_call = ''`). Läuft in der Schreibtransaktion
/// von `Store::migrate`.
pub(super) fn add_own_call(c: &rusqlite::Connection) -> Result<(), String> {
    for (table, create) in CALL_TABLES {
        let cols = table_columns(c, table)?;
        if cols.is_empty() || cols.iter().any(|n| n == "own_call") {
            continue;
        }
        rebuild_table(c, table, create, &cols)?;
    }
    Ok(())
}

/// Version 4: `mail_messages` ohne Spalte `account` mit dem Schlüssel
/// `(own_call, account, folder, board, remote_id)` neu bauen; alle
/// vorhandenen Zeilen gehören zur PR-Box (`prbox`). Wiederholbar, läuft
/// nach [`add_own_call`] in der Schreibtransaktion von `Store::migrate`.
pub(super) fn add_account(c: &rusqlite::Connection) -> Result<(), String> {
    let cols = table_columns(c, "mail_messages")?;
    if cols.is_empty() || cols.iter().any(|n| n == "account") {
        return Ok(());
    }
    rebuild_table(c, "mail_messages", MESSAGES, &cols)
}

/// Baut `table` (bisherige Spalten `cols`) nach `create` neu: neue Tabelle
/// anlegen, alle Zeilen übernehmen (Zeilennummern bleiben), alte entfernen,
/// neue umbenennen. Neue Spalten (`own_call`, `account`, fehlende
/// `LATE_COLUMNS`) bekommen ihren Vorgabewert.
fn rebuild_table(
    c: &rusqlite::Connection,
    table: &str,
    create: &str,
    cols: &[String],
) -> Result<(), String> {
    let tmp = format!("{table}_new");
    c.execute_batch(&format!("DROP TABLE IF EXISTS {tmp};"))
        .map_err(map_err)?;
    c.execute_batch(&create.replacen(table, &tmp, 1))
        .map_err(map_err)?;
    let new_cols = table_columns(c, &tmp)?;
    let common: Vec<String> = cols
        .iter()
        .filter(|n| new_cols.contains(n))
        .map(|n| format!("\"{n}\""))
        .collect();
    let list = common.join(", ");
    c.execute_batch(&format!(
        "INSERT INTO {tmp} ({list}) SELECT {list} FROM {table};"
    ))
    .map_err(map_err)?;
    // Höchste je vergebene Zeilennummer (AUTOINCREMENT) erhalten.
    let seq: i64 = if table == "mail_messages" {
        c.query_row(
            "SELECT max(COALESCE((SELECT seq FROM sqlite_sequence \
             WHERE name = 'mail_messages'), 0), \
             COALESCE((SELECT max(id) FROM mail_messages), 0))",
            [],
            |r| r.get(0),
        )
        .map_err(map_err)?
    } else {
        0
    };
    c.execute_batch(&format!(
        "DROP TABLE {table}; ALTER TABLE {tmp} RENAME TO {table};"
    ))
    .map_err(map_err)?;
    if seq > 0 {
        c.execute(
            "DELETE FROM sqlite_sequence WHERE name = 'mail_messages'",
            [],
        )
        .map_err(map_err)?;
        c.execute(
            "INSERT INTO sqlite_sequence (name, seq) VALUES ('mail_messages', ?1)",
            [seq],
        )
        .map_err(map_err)?;
    }
    Ok(())
}

/// Spaltennamen einer Tabelle (leer, wenn es sie nicht gibt).
fn table_columns(c: &rusqlite::Connection, table: &str) -> Result<Vec<String>, String> {
    let mut st = c
        .prepare("SELECT name FROM pragma_table_info(?1)")
        .map_err(map_err)?;
    let rows = st.query_map([table], |r| r.get(0)).map_err(map_err)?;
    rows.collect::<Result<_, _>>().map_err(map_err)
}

/// Tabellen des Mail-Spiegels (nie im Backup).
pub(super) const TABLES: &[&str] = &["mail_messages", "mail_groups", "mail_meta", "mail_gaps"];

/// Spalten, die nach den ersten Entwicklungsständen von Version 3 dazukamen
/// (Name, Definition); fehlende werden beim Öffnen ergänzt.
pub(super) const LATE_COLUMNS: &[(&str, &str)] = &[
    ("held", "INTEGER NOT NULL DEFAULT 0"),
    // Rohbytes des Textes (nur 7plus-Mails), unverändert von der Leitung.
    ("raw_body", "BLOB"),
    // Verschlüsselte hamterm-Mail (9.11): Rüstung im Text (empfangen) bzw.
    // Umschlag in `raw_body` (Postausgang/Gesendet).
    ("encrypted", "INTEGER NOT NULL DEFAULT 0"),
    // Text soll beim nächsten Funk-Abruf geholt werden (Phase 7a).
    ("fetch_pending", "INTEGER NOT NULL DEFAULT 0"),
    // Boxweite Funk-Nummer der MBL-Boxen (BPQ/FBB), getrennt von `article_no`.
    ("radio_no", "INTEGER"),
    // Entwurf: alle Felder des Schreibfensters als JSON (nur Ordner `drafts`).
    ("draft", "TEXT"),
];

/// Schlüssel in `mail_meta`: Zeitpunkt (ms) des letzten erfolgreichen
/// Abgleichs; je Rufzeichen als `last_sync_ms:<CALL>` ([`last_sync_key`]),
/// ohne Rufzeichen nur noch vor [`Store::migrate_mail_to`].
const META_LAST_SYNC: &str = "last_sync_ms";
/// Schlüssel in `mail_meta`: Kennung der MBL-Box, zu der die Funk-Nummern
/// gehören (z. B. `bpq:OE2XZR-8`); je Rufzeichen als `radio_box:<CALL>`.
const META_RADIO_BOX: &str = "radio_box";
/// Schlüssel in `mail_meta`: höchste gesehene Funk-Nummer; je Rufzeichen als
/// `radio_high:<CALL>`.
const META_RADIO_HIGH: &str = "radio_high";

/// Schlüssel der Box-Kennung von `call` in `mail_meta`.
pub(super) fn radio_box_key(call: &str) -> String {
    format!("{META_RADIO_BOX}:{call}")
}

/// Schlüssel des Funk-Höchststands von `call` in `mail_meta`.
pub(super) fn radio_high_key(call: &str) -> String {
    format!("{META_RADIO_HIGH}:{call}")
}

/// Schlüssel des letzten Abgleichs von `call` in `mail_meta`.
pub(super) fn last_sync_key(call: &str) -> String {
    format!("{META_LAST_SYNC}:{call}")
}
/// Schlüssel in `mail_meta` (app-weit): Rufzeichen, dem die Zeilen aus der
/// Zeit vor Mail je Rufzeichen zugeordnet werden ([`Store::mail_migration_owner`]).
const META_MIGRATION_OWNER: &str = "mail_migration_owner";
/// Schlüssel in `mail_meta`: Rubrik-Kennungen sind auf die nackte BID umgestellt.
const META_BOARD_RIDS_BARE: &str = "board_rids_bare";

/// Fehler beim Ändern einer Postausgangs-Mail mit Rohtext (7plus-Teil).
pub const MSG_RAW_NOT_EDITABLE: &str = "7plus-Teile sind nicht bearbeitbar";
/// Fehler beim Ändern einer verschlüsselten Postausgangs-Mail: der Umschlag
/// wird nie neu verschlüsselt, nur unverändert gesendet.
pub const MSG_ENC_NOT_EDITABLE: &str = "Verschlüsselte Mails sind nicht bearbeitbar";
/// Fehler beim Ändern einer Postausgangs-Mail mit Anhang nur über den Text
/// (die Anhänge gingen verloren); ändern über [`Store::mail_update_outbox_mime`].
pub const MSG_MIME_TEXT_ONLY: &str = "Mail mit Anhang: Text allein nicht änderbar";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MailFolder {
    Inbox,
    Outbox,
    Sent,
    Board,
    /// Entwürfe: nur lokal, von keinem Abgleich berührt.
    Drafts,
}

/// Konto einer Mail: PR-Box (Abgleich mit der Mailbox, bisheriges Konto)
/// oder Winlink.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MailAccount {
    #[default]
    PrBox,
    Winlink,
}

impl MailAccount {
    pub fn as_str(self) -> &'static str {
        match self {
            MailAccount::PrBox => "prbox",
            MailAccount::Winlink => "winlink",
        }
    }

    fn parse(s: &str) -> MailAccount {
        match s {
            "winlink" => MailAccount::Winlink,
            _ => MailAccount::PrBox,
        }
    }
}

impl MailFolder {
    pub fn as_str(self) -> &'static str {
        match self {
            MailFolder::Inbox => "inbox",
            MailFolder::Outbox => "outbox",
            MailFolder::Sent => "sent",
            MailFolder::Board => "board",
            MailFolder::Drafts => "drafts",
        }
    }

    pub(super) fn parse(s: &str) -> MailFolder {
        match s {
            "outbox" => MailFolder::Outbox,
            "sent" => MailFolder::Sent,
            "board" => MailFolder::Board,
            "drafts" => MailFolder::Drafts,
            _ => MailFolder::Inbox,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MailMessage {
    pub id: i64,
    pub folder: MailFolder,
    pub board: String,
    pub remote_id: String,
    pub article_no: Option<i64>,
    /// Boxweite Funk-Nummer (BPQ/FBB), nie mit `article_no` vermischt.
    pub radio_no: Option<i64>,
    pub from_addr: String,
    pub to_addr: String,
    pub subject: String,
    pub date_ms: Option<i64>,
    pub size: i64,
    pub lines: i64,
    pub body: Option<String>,
    pub unread: bool,
    pub delete_pending: bool,
    pub gone: bool,
    pub error: Option<String>,
    pub created_ms: i64,
    /// Postausgang: Zustellung unklar (Box hat nach dem Text nicht bestätigt);
    /// wird nicht automatisch erneut gesendet.
    pub held: bool,
    /// Rohbytes des Textes gespeichert (7plus-Mail oder verschlüsselter
    /// Umschlag im Postausgang/Gesendet).
    pub has_raw: bool,
    /// Verschlüsselte hamterm-Mail (9.11). Empfangen: `body` ist die
    /// Rohfassung (wird bei jedem Öffnen entschlüsselt). Postausgang/Gesendet:
    /// `body` ist der eigene Klartext, `raw_body` der gesendete Umschlag.
    pub encrypted: bool,
    /// MIME-Mail mit Dateianhang (Vorprüfung in der Datenbank, für die
    /// Büroklammer in der Liste).
    pub has_attachment: bool,
    /// Anhänge; nur gefüllt, wenn die Oberfläche die Mail öffnet (dann ist
    /// `body` nur noch der lesbare Text, siehe [`Store::mail_view`]).
    pub attachments: Vec<crate::mail::mime::Attachment>,
    /// Text ist für den nächsten Funk-Abruf vorgemerkt.
    pub fetch_pending: bool,
    /// Eigenes Grundrufzeichen, dem die Mail gehört.
    pub own_call: String,
    /// Konto (PR-Box oder Winlink).
    pub account: MailAccount,
}

/// Neue Mail aus dem Abgleich.
#[derive(Clone, Debug)]
pub struct NewMail {
    pub folder: MailFolder,
    pub board: String,
    pub remote_id: String,
    pub article_no: Option<i64>,
    /// Boxweite Funk-Nummer (BPQ/FBB).
    pub radio_no: Option<i64>,
    pub from_addr: String,
    pub to_addr: String,
    pub subject: String,
    pub date_ms: Option<i64>,
    pub size: i64,
    pub lines: i64,
    pub body: Option<String>,
    pub raw_headers: String,
    pub unread: bool,
    /// Rohbytes des Textes (nur bei 7plus-Mails, sonst `None`).
    pub raw: Option<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MailGroup {
    pub name: String,
    pub subscribed: bool,
    pub since_ms: i64,
    pub max_age_days: u32,
    pub last_article: i64,
    pub article_count: i64,
    /// Ungelesene Artikel (lokal, ohne gelöschte).
    pub unread: i64,
}

/// Lücke in der Artikelnummerierung einer Rubrik (`lo..=hi`, noch nicht
/// geholt). `want`: 0 = nur angezeigt, 1 = nächsten Block holen, 2 = ganz holen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MailGap {
    pub board: String,
    pub lo: i64,
    pub hi: i64,
    pub want: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct MailCounts {
    pub inbox_unread: i64,
    pub outbox: i64,
    /// Entwürfe (nur lokal).
    pub drafts: i64,
    /// (Gruppenname, ungelesen) der abonnierten Rubriken.
    pub boards: Vec<(String, i64)>,
}

pub(super) fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Spaltenliste; der Text wird je nach Bedarf gelesen oder durch `NULL` ersetzt.
pub(super) fn columns(with_body: bool) -> String {
    format!(
        "id, folder, board, remote_id, article_no, from_addr, to_addr, subject, date_ms, size, \
         lines, {} AS body, unread, delete_pending, gone, error, created_ms, held, \
         raw_body IS NOT NULL AS has_raw, encrypted, \
         (raw_headers LIKE '%name=%' OR (raw_headers LIKE '%multipart/%' \
          AND body LIKE '%name=%')) AS has_attachment, fetch_pending, own_call, radio_no, account",
        if with_body { "body" } else { "NULL" }
    )
}

pub(super) fn row_to_message(r: &Row<'_>) -> rusqlite::Result<MailMessage> {
    Ok(MailMessage {
        id: r.get(0)?,
        folder: MailFolder::parse(&r.get::<_, String>(1)?),
        board: r.get(2)?,
        remote_id: r.get(3)?,
        article_no: r.get(4)?,
        from_addr: r.get(5)?,
        to_addr: r.get(6)?,
        subject: r.get(7)?,
        date_ms: r.get(8)?,
        size: r.get(9)?,
        lines: r.get(10)?,
        body: r.get(11)?,
        unread: r.get::<_, i64>(12)? != 0,
        delete_pending: r.get::<_, i64>(13)? != 0,
        gone: r.get::<_, i64>(14)? != 0,
        error: r.get(15)?,
        created_ms: r.get(16)?,
        held: r.get::<_, i64>(17)? != 0,
        has_raw: r.get::<_, i64>(18)? != 0,
        encrypted: r.get::<_, i64>(19)? != 0,
        has_attachment: r.get::<_, Option<i64>>(20)?.unwrap_or(0) != 0,
        attachments: Vec::new(),
        fetch_pending: r.get::<_, i64>(21)? != 0,
        own_call: r.get(22)?,
        radio_no: r.get(23)?,
        account: MailAccount::parse(&r.get::<_, String>(24)?),
    })
}

/// `%`, `_` und `\` im Suchtext maskieren (für `LIKE ... ESCAPE '\'`).
pub(super) fn like_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        if matches!(c, '%' | '_' | '\\') {
            o.push('\\');
        }
        o.push(c);
    }
    o
}

pub(super) fn line_count(body: &str) -> i64 {
    body.lines().count() as i64
}

pub(super) fn enc_flag(body: Option<&str>) -> bool {
    body.is_some_and(crate::mail::crypt::is_encrypted)
}

/// Rufzeichen eines Absenders: ohne Anzeigename/Klammern und ohne `@…`, groß.
pub(super) fn call_of(addr: &str) -> String {
    let inner = match (addr.find('<'), addr.rfind('>')) {
        (Some(a), Some(b)) if a < b => &addr[a + 1..b],
        _ => addr,
    };
    let inner = inner.split('@').next().unwrap_or("");
    inner
        .trim_matches(|c: char| c.is_whitespace() || c == '"' || c == '<' || c == '>')
        .to_ascii_uppercase()
}

/// Passt eine Zeile der Box-Liste (ohne Absender) zur Mail? Datum (UTC),
/// Zeit (falls bekannt), Betreff beginnt mit dem (evtl. gekürzten)
/// Listentitel, Zeilenzahl ±1.
pub(super) fn listed_rest_matches(
    subject: &str,
    date_ms: Option<i64>,
    lines: i64,
    day: (u32, u32, u32),
    time: Option<(u32, u32)>,
    subject_prefix: &str,
    listed_lines: u32,
) -> bool {
    use chrono::{Datelike, NaiveDate};
    let Some(dt) = date_ms.and_then(chrono::DateTime::from_timestamp_millis) else {
        return false;
    };
    let dt = dt.naive_utc();
    match time {
        // Box und Mailkopf runden die Minute verschieden (Mitschnitt: 09:23/09:24).
        // Mit Uhrzeit (eigenes Fach) sind Absender, Betreff und Zeitpunkt
        // eindeutig genug: Die Zeilenzahl der Liste darf dann beliebig
        // abweichen (beobachtet 23.12.2026: Liste 14, gespeichert 10 Zeilen;
        // vorher wurde die Mail nie wiedererkannt).
        Some((h, m)) => {
            NaiveDate::from_ymd_opt(day.2 as i32, day.1, day.0)
                .and_then(|d| d.and_hms_opt(h, m, 0))
                .is_some_and(|l| (dt - l).num_seconds().abs() < 120)
                && if subject_prefix.trim().is_empty() {
                    // Leerer Listentitel passt zu jedem Betreff: dann wie
                    // bisher auch die Zeilenzahl prüfen.
                    subject_lines_match(subject, lines, subject_prefix, listed_lines)
                } else {
                    subject_prefix_matches(subject, subject_prefix)
                }
        }
        None => {
            (dt.day(), dt.month(), dt.year() as u32) == day
                && subject_lines_match(subject, lines, subject_prefix, listed_lines)
        }
    }
}

/// Betreff beginnt mit dem Listentitel (ohne `(BIN) ` auf beiden Seiten).
pub(super) fn subject_prefix_matches(subject: &str, listed: &str) -> bool {
    let bin = |s: &str| {
        let t = s.trim_start();
        match t.get(..5) {
            Some(p) if p.eq_ignore_ascii_case("(BIN)") => t[5..].trim_start().to_string(),
            _ => s.to_string(),
        }
    };
    bin(subject).trim_end().starts_with(bin(listed).trim_end())
}

/// Betreff beginnt mit dem Listentitel (ohne `(BIN) ` der Box-Liste);
/// Zeilen: der Mailtext (POP3) weicht um bis zu 3 Zeilen von der Liste ab
/// (eigener Bestand: +2 und −2). Binärmails zeigt die
/// Liste mit 0 Zeilen: dort keine Zeilenprüfung.
pub(super) fn subject_lines_match(
    subject: &str,
    lines: i64,
    listed: &str,
    listed_lines: u32,
) -> bool {
    let bin = |s: &str| {
        let t = s.trim_start();
        match t.get(..5) {
            Some(p) if p.eq_ignore_ascii_case("(BIN)") => Some(t[5..].trim_start().to_string()),
            _ => None,
        }
    };
    let listed_bin = bin(listed);
    let prefix = listed_bin.clone().unwrap_or_else(|| listed.to_string());
    let subj = bin(subject).unwrap_or_else(|| subject.to_string());
    let diff = lines - i64::from(listed_lines);
    subj.trim_end().starts_with(prefix.trim_end()) && (listed_bin.is_some() || diff.abs() <= 3)
}

/// Zeile des Posteingangs für [`super::MailScope::merge_inbox_titles`].
pub(super) struct InboxRow {
    pub(super) id: i64,
    pub(super) remote_id: String,
    pub(super) article_no: Option<i64>,
    pub(super) from_addr: String,
    pub(super) subject: String,
    pub(super) date_ms: Option<i64>,
    pub(super) lines: i64,
    pub(super) has_body: bool,
    pub(super) deleted: bool,
    pub(super) delete_pending: bool,
    pub(super) fetch_pending: bool,
}

/// Liegt `ms` (UTC) höchstens 7 Tage vor bzw. 1 Tag nach dem Listentag?
pub(super) fn near_day(ms: i64, day: (u32, u32, u32)) -> bool {
    let Some(d) = chrono::NaiveDate::from_ymd_opt(day.2 as i32, day.1, day.0) else {
        return false;
    };
    chrono::DateTime::from_timestamp_millis(ms)
        .is_some_and(|dt| (-1..=7).contains(&(d - dt.naive_utc().date()).num_days()))
}

/// Gleiche Kriterien wie [`super::MailScope::find_listed`], für eine bekannte Mail.
#[allow(clippy::too_many_arguments)]
pub(crate) fn listed_matches(
    m: &MailMessage,
    from: &str,
    day: (u32, u32, u32),
    time: Option<(u32, u32)>,
    subject_prefix: &str,
    lines: u32,
) -> bool {
    listed_fields_match(
        &m.from_addr,
        &m.subject,
        m.date_ms,
        m.lines,
        from,
        day,
        time,
        subject_prefix,
        lines,
    )
}

/// Wie [`listed_matches`], mit den Feldern der Mail einzeln (Mail noch nicht
/// gespeichert).
#[allow(clippy::too_many_arguments)]
pub(crate) fn listed_fields_match(
    mail_from: &str,
    mail_subject: &str,
    mail_date_ms: Option<i64>,
    mail_lines: i64,
    from: &str,
    day: (u32, u32, u32),
    time: Option<(u32, u32)>,
    subject_prefix: &str,
    lines: u32,
) -> bool {
    call_of(mail_from) == call_of(from)
        && listed_rest_matches(
            mail_subject,
            mail_date_ms,
            mail_lines,
            day,
            time,
            subject_prefix,
            lines,
        )
}

pub(super) fn gap_add_in(
    c: &rusqlite::Connection,
    call: &str,
    board: &str,
    lo: i64,
    hi: i64,
    want: u8,
) -> Result<(), String> {
    let (lo, hi) = if lo <= hi { (lo, hi) } else { (hi, lo) };
    let mut st = c
        .prepare(
            "SELECT lo, hi, want FROM mail_gaps \
             WHERE own_call = ?4 AND board = ?1 AND lo <= ?3 + 1 AND hi >= ?2 - 1",
        )
        .map_err(map_err)?;
    let hit: Vec<(i64, i64, u8)> = st
        .query_map(params![board, lo, hi, call], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? as u8))
        })
        .map_err(map_err)?
        .collect::<Result<_, _>>()
        .map_err(map_err)?;
    let (mut nlo, mut nhi, mut nwant) = (lo, hi, want);
    for (l, h, w) in &hit {
        nlo = nlo.min(*l);
        nhi = nhi.max(*h);
        nwant = nwant.max(*w);
        c.execute(
            "DELETE FROM mail_gaps WHERE own_call = ?3 AND board = ?1 AND lo = ?2",
            params![board, l, call],
        )
        .map_err(map_err)?;
    }
    c.execute(
        "INSERT INTO mail_gaps (own_call, board, lo, hi, want) VALUES (?5, ?1, ?2, ?3, ?4)",
        params![board, nlo, nhi, nwant, call],
    )
    .map_err(map_err)?;
    Ok(())
}

pub(super) fn row_to_gap(r: &Row<'_>) -> rusqlite::Result<MailGap> {
    Ok(MailGap {
        board: r.get(0)?,
        lo: r.get(1)?,
        hi: r.get(2)?,
        want: r.get::<_, i64>(3)?.clamp(0, 2) as u8,
    })
}

impl Store {
    /// Eine Mail samt Text.
    pub fn mail_get(&self, id: i64) -> Result<Option<MailMessage>, String> {
        let sql = format!("SELECT {} FROM mail_messages WHERE id = ?1", columns(true));
        self.conn
            .query_row(&sql, [id], row_to_message)
            .optional()
            .map_err(map_err)
    }

    /// Wie [`Store::mail_get`], aber ohne lokal gelöschte (für die Oberfläche).
    pub fn mail_get_visible(&self, id: i64) -> Result<Option<MailMessage>, String> {
        let sql = format!(
            "SELECT {} FROM mail_messages WHERE id = ?1 AND deleted = 0",
            columns(true)
        );
        self.conn
            .query_row(&sql, [id], row_to_message)
            .optional()
            .map_err(map_err)
    }

    /// Wie [`Store::mail_get_visible`], aber für die Anzeige: Eine MIME-Mail
    /// wird zerlegt, `body` ist dann nur ihr Text, `attachments` die Anhänge.
    /// Verschlüsselte Mails bleiben unberührt (Rohfassung zum Entschlüsseln).
    pub fn mail_view(&self, id: i64) -> Result<Option<MailMessage>, String> {
        let Some(mut m) = self.mail_get_visible(id)? else {
            return Ok(None);
        };
        if m.encrypted {
            return Ok(Some(m));
        }
        if let Some(body) = m.body.as_deref() {
            let headers = self.mail_raw_headers(id)?.unwrap_or_default();
            if let Some(v) = crate::mail::mime::view(&headers, body) {
                m.has_attachment = !v.attachments.is_empty();
                m.body = Some(v.text);
                m.attachments = v.attachments;
            }
        }
        Ok(Some(m))
    }

    /// Anhang `index` einer sichtbaren Mail samt Inhalt.
    pub fn mail_attachment(
        &self,
        id: i64,
        index: u32,
    ) -> Result<Option<(crate::mail::mime::Attachment, Vec<u8>)>, String> {
        let Some(m) = self.mail_get_visible(id)? else {
            return Ok(None);
        };
        let (Some(body), false) = (m.body.as_deref(), m.encrypted) else {
            return Ok(None);
        };
        let headers = self.mail_raw_headers(id)?.unwrap_or_default();
        Ok(crate::mail::mime::attachment(&headers, body, index))
    }

    /// Text setzen; der Merker „verschlüsselt“ folgt dem Text, außer im
    /// Postausgang/Gesendet: dort ist `body` der eigene Klartext einer
    /// verschlüsselten Mail und der Merker bleibt (nie zurück auf Klartext).
    pub fn mail_set_body(&self, id: i64, body: &str) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE mail_messages SET body = ?2, lines = ?3, encrypted = CASE                  WHEN folder IN ('outbox', 'sent') THEN MAX(encrypted, ?4) ELSE ?4 END                  WHERE id = ?1",
                params![id, body, line_count(body), enc_flag(Some(body))],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Text und Originalkopf eines geholten Rubrik-Artikels speichern.
    pub fn mail_set_article(&self, id: i64, body: &str, headers: &str) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE mail_messages SET body = ?2, lines = ?3, raw_headers = ?4, encrypted = ?5 \
                 WHERE id = ?1",
                params![id, body, line_count(body), headers, enc_flag(Some(body))],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Rohbytes des Textes speichern (7plus-Mail; Bytes bleiben unverändert).
    pub fn mail_set_raw(&self, id: i64, raw: &[u8]) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE mail_messages SET raw_body = ?2 WHERE id = ?1",
                params![id, raw],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Gespeicherte Rohbytes des Textes; `None`, wenn keine gespeichert sind
    /// oder es die Mail nicht gibt.
    pub fn mail_raw(&self, id: i64) -> Result<Option<Vec<u8>>, String> {
        self.conn
            .query_row(
                "SELECT raw_body FROM mail_messages WHERE id = ?1",
                [id],
                |r| r.get::<_, Option<Vec<u8>>>(0),
            )
            .optional()
            .map(Option::flatten)
            .map_err(map_err)
    }

    /// Originalkopf (leer, wenn nicht gespeichert); `None`, wenn es die Mail
    /// nicht (mehr) gibt.
    pub fn mail_raw_headers(&self, id: i64) -> Result<Option<String>, String> {
        self.conn
            .query_row(
                "SELECT raw_headers FROM mail_messages WHERE id = ?1 AND deleted = 0",
                [id],
                |r| r.get(0),
            )
            .optional()
            .map_err(map_err)
    }

    pub fn mail_mark_read(&self, id: i64, read: bool) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE mail_messages SET unread = ?2 WHERE id = ?1",
                params![id, !read],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Lokal löschen: Posteingang merkt zusätzlich das Löschen in der Box vor,
    /// Rubrik/Gesendet nur lokal (Zeile bleibt als Marke gegen erneutes Holen),
    /// Postausgang und Entwürfe werden ganz entfernt.
    pub fn mail_delete_local(&self, id: i64) -> Result<(), String> {
        let tx = self.write_tx()?;
        let folder: Option<String> = tx
            .query_row(
                "SELECT folder FROM mail_messages WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()
            .map_err(map_err)?;
        match folder.as_deref().map(MailFolder::parse) {
            None => {}
            Some(MailFolder::Outbox | MailFolder::Drafts) => {
                tx.execute("DELETE FROM mail_messages WHERE id = ?1", [id])
                    .map_err(map_err)?;
            }
            Some(MailFolder::Inbox) => {
                tx.execute(
                    "UPDATE mail_messages SET deleted = 1, delete_pending = 1, unread = 0 \
                     WHERE id = ?1",
                    [id],
                )
                .map_err(map_err)?;
            }
            Some(MailFolder::Sent | MailFolder::Board) => {
                tx.execute(
                    "UPDATE mail_messages SET deleted = 1, unread = 0 WHERE id = ?1",
                    [id],
                )
                .map_err(map_err)?;
            }
        }
        tx.commit().map_err(map_err)
    }

    /// Löschen in der Box erledigt. Die Box-Nummer wird vergessen: sie ist
    /// frei, und als „höchste bekannte Nummer“ hielte sie der nächste
    /// Funk-Abgleich sonst für eine Umnummerierung.
    pub fn mail_delete_done(&self, id: i64) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE mail_messages SET delete_pending = 0, article_no = NULL WHERE id = ?1",
                [id],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Ändert eine Postausgangs-Mail mit Anhang (neu gebaute MIME-Mail);
    /// `false`, wenn sie dort nicht (mehr) liegt.
    pub fn mail_update_outbox_mime(
        &self,
        id: i64,
        to: &str,
        subject: &str,
        body: &str,
        headers: &str,
    ) -> Result<bool, String> {
        let n = self
            .conn
            .execute(
                "UPDATE mail_messages SET to_addr = ?2, subject = ?3, body = ?4, size = ?5, \
                 lines = ?6, raw_headers = ?7, error = NULL, held = 0 \
                 WHERE id = ?1 AND folder = 'outbox' AND raw_body IS NULL AND encrypted = 0",
                params![
                    id,
                    to,
                    subject,
                    body,
                    body.len() as i64,
                    line_count(body),
                    headers
                ],
            )
            .map_err(map_err)?;
        Ok(n > 0)
    }

    /// Ändert eine Mail im Postausgang (löscht Fehlertext und Sperre wegen
    /// unklarer Zustellung); `false`, wenn
    /// sie dort nicht (mehr) liegt, z. B. inzwischen gesendet. 7plus-Teile
    /// (Rohtext) sind nicht bearbeitbar (Fehler).
    pub fn mail_update_outbox(
        &self,
        id: i64,
        to: &str,
        subject: &str,
        body: &str,
    ) -> Result<bool, String> {
        let raw: Option<(bool, bool, bool)> = self
            .conn
            .query_row(
                "SELECT raw_body IS NOT NULL, encrypted != 0, raw_headers != '' \
                 FROM mail_messages WHERE id = ?1 AND folder = 'outbox'",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(map_err)?;
        match raw {
            Some((_, true, _)) => return Err(MSG_ENC_NOT_EDITABLE.into()),
            Some((true, false, _)) => return Err(MSG_RAW_NOT_EDITABLE.into()),
            Some((false, false, true)) => return Err(MSG_MIME_TEXT_ONLY.into()),
            _ => {}
        }
        let n = self
            .conn
            .execute(
                "UPDATE mail_messages SET to_addr = ?2, subject = ?3, body = ?4, size = ?5, \
                 lines = ?6, error = NULL, held = 0 WHERE id = ?1 AND folder = 'outbox'",
                params![id, to, subject, body, body.len() as i64, line_count(body)],
            )
            .map_err(map_err)?;
        Ok(n > 0)
    }

    /// Zustellung unklar: Mail bleibt mit Hinweis im Postausgang und wird
    /// erst nach ausdrücklichem Senden oder Ändern wieder versucht.
    pub fn mail_hold(&self, id: i64, err: &str) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE mail_messages SET held = 1, error = ?2 WHERE id = ?1 AND folder = 'outbox'",
                params![id, err],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Hebt die Sperre auf (Nutzer sendet trotzdem); `false`, wenn die Mail
    /// nicht (mehr) im Postausgang liegt.
    pub fn mail_release(&self, id: i64) -> Result<bool, String> {
        let n = self
            .conn
            .execute(
                "UPDATE mail_messages SET held = 0, error = NULL \
                 WHERE id = ?1 AND folder = 'outbox'",
                [id],
            )
            .map_err(map_err)?;
        Ok(n > 0)
    }

    /// Postausgang → Gesendet.
    pub fn mail_sent_ok(&self, id: i64, now_ms: i64) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE mail_messages SET folder = 'sent', date_ms = ?2, error = NULL, unread = 0, \
                 held = 0 WHERE id = ?1 AND folder = 'outbox'",
                params![id, now_ms],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Sendefehler: Mail bleibt im Postausgang, der Fehlertext wird angezeigt.
    pub fn mail_sent_err(&self, id: i64, err: &str) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE mail_messages SET error = ?2 WHERE id = ?1 AND folder = 'outbox'",
                params![id, err],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Text für den nächsten Funk-Abruf vormerken bzw. die Vormerkung löschen.
    pub fn mail_set_fetch_pending(&self, id: i64, on: bool) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE mail_messages SET fetch_pending = ?2 WHERE id = ?1",
                params![id, on],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Funk-Nummer (MBL-Box) setzen.
    pub fn mail_set_radio_no(&self, id: i64, n: i64) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE mail_messages SET radio_no = ?2 WHERE id = ?1",
                params![id, n],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Funk-Nummer vergessen.
    pub fn mail_clear_radio_no(&self, id: i64) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE mail_messages SET radio_no = NULL WHERE id = ?1",
                [id],
            )
            .map_err(map_err)?;
        Ok(())
    }

    pub fn mail_set_article_no(&self, id: i64, n: i64) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE mail_messages SET article_no = ?2 WHERE id = ?1",
                params![id, n],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Betreff setzen (voller Titel aus dem Mailkopf statt des gekürzten
    /// Listentitels).
    pub fn mail_set_subject(&self, id: i64, subject: &str) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE mail_messages SET subject = ?2 WHERE id = ?1",
                params![id, subject],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Nummer in der Box vergessen (passt nicht mehr zur Mail).
    pub fn mail_clear_article_no(&self, id: i64) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE mail_messages SET article_no = NULL WHERE id = ?1",
                [id],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Kennung übernehmen (Ersatzkennung → BID). Gibt es im selben Ordner/der
    /// selben Rubrik schon eine Mail mit `rid`, ist `id` eine Doppelte: die
    /// vorhandene erhält fehlenden Text, Kopf, Rohbytes und die Box-Nummer von
    /// `id`; die zusammengeführte Zeile übernimmt danach die Zeilennummer
    /// `id` (die Oberfläche zeigt gerade `id` und findet die Mail so wieder). Ist die vorhandene aber lokal gelöscht
    /// (auch mit noch ausstehendem Löschen in der Box), gewinnt die sichtbare Zeile
    /// `id`: Der Nutzer hat ihren Inhalt gerade angefordert, sie soll nicht
    /// verschwinden; ein noch ausstehendes Löschen in der Box entfällt damit
    /// (die Mail ist wieder da und lässt sich erneut löschen). Ohne diese
    /// Regel verschwand die angeforderte Mail in der gelöschten („Mail nicht
    /// gefunden“, beobachtet 23.12.2026). Die gelöschte Doppelte fällt weg, `id` übernimmt die
    /// Kennung (und ist damit selbst die Marke gegen erneutes Holen). Anders
    /// als bei der einmaligen Umstellung `mail_normalize_board_rids`, wo
    /// „gelöscht“ gewinnt: dort fordert niemand gerade einen Inhalt an.
    /// Liefert die verbleibende Zeile.
    pub fn mail_adopt_rid(&self, id: i64, rid: &str) -> Result<i64, String> {
        let tx = self.write_tx()?;
        let other: Option<(i64, bool, bool)> = tx
            .query_row(
                "SELECT o.id, o.deleted = 1, o.deleted = 0 FROM mail_messages o JOIN mail_messages m ON m.id = ?1                  WHERE o.own_call = m.own_call AND o.account = m.account AND o.folder = m.folder AND o.board = m.board AND o.remote_id = ?2                  AND o.id != ?1",
                params![id, rid],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(map_err)?;
        let keep = match other {
            Some((o, true, _)) => {
                tx.execute("DELETE FROM mail_messages WHERE id = ?1", [o])
                    .map_err(map_err)?;
                tx.execute(
                    "UPDATE mail_messages SET remote_id = ?2 WHERE id = ?1",
                    params![id, rid],
                )
                .map_err(map_err)?;
                id
            }
            None => {
                tx.execute(
                    "UPDATE mail_messages SET remote_id = ?2 WHERE id = ?1",
                    params![id, rid],
                )
                .map_err(map_err)?;
                id
            }
            Some((o, false, visible)) => {
                tx.execute(
                    "UPDATE mail_messages SET                      body = COALESCE(body, (SELECT body FROM mail_messages WHERE id = ?1)),                      lines = CASE WHEN body IS NULL THEN                          (SELECT lines FROM mail_messages WHERE id = ?1) ELSE lines END,                      raw_headers = CASE WHEN raw_headers = '' THEN                          (SELECT raw_headers FROM mail_messages WHERE id = ?1)                          ELSE raw_headers END,                      raw_body = COALESCE(raw_body,                          (SELECT raw_body FROM mail_messages WHERE id = ?1)),                      encrypted = CASE WHEN body IS NULL THEN                          (SELECT encrypted FROM mail_messages WHERE id = ?1) ELSE encrypted END,                      article_no = COALESCE((SELECT article_no FROM mail_messages                          WHERE id = ?1), article_no)                      WHERE id = ?2",
                    params![id, o],
                )
                .map_err(map_err)?;
                tx.execute("DELETE FROM mail_messages WHERE id = ?1", [id])
                    .map_err(map_err)?;
                if visible {
                    // Die angeforderte Zeile (die Oberfläche zeigt sie gerade)
                    // behält ihre Nummer: die zusammengeführte zieht dorthin.
                    tx.execute(
                        "UPDATE mail_messages SET id = ?1 WHERE id = ?2",
                        params![id, o],
                    )
                    .map_err(map_err)?;
                    id
                } else {
                    o
                }
            }
        };
        tx.commit().map_err(map_err)?;
        Ok(keep)
    }

    /// Titel-Eintrag mit der vollständigen Mail füllen: Kennung, Kopf, Text,
    /// Rohbytes, Betreff usw. von `m`. Lesestand, Box-Nummer und „lokal
    /// gelöscht“ bleiben. `m.remote_id` darf im Ordner noch nicht vergeben sein.
    pub fn mail_fill_title(&self, id: i64, m: &NewMail) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE mail_messages SET remote_id = ?2, from_addr = ?3, to_addr = ?4, \
                 subject = ?5, date_ms = ?6, size = ?7, lines = ?8, body = ?9, \
                 raw_headers = ?10, raw_body = ?11, encrypted = ?12, fetch_pending = 0, \
                 gone = 0 WHERE id = ?1",
                params![
                    id,
                    m.remote_id,
                    m.from_addr,
                    m.to_addr,
                    m.subject,
                    m.date_ms,
                    m.size,
                    m.lines,
                    m.body,
                    m.raw_headers,
                    m.raw,
                    enc_flag(m.body.as_deref()),
                ],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Rubrik-Kennungen früherer Stände (`BID@box`, auch `<BID@box>`) auf die
    /// nackte BID umstellen, wie sie auch über Funk gespeichert wird. Läuft
    /// einmal (Merker in `mail_meta`), alles in einer Transaktion. Gibt es die
    /// BID schon, werden beide Zeilen zusammengeführt: gelesen/gelöscht, wenn
    /// eine es ist, längerer Betreff, Text/Kopf/Rohbytes/Nummer von der, die
    /// sie hat.
    pub(crate) fn mail_normalize_board_rids(&self) -> Result<(), String> {
        let done: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM mail_meta WHERE key = ?1",
                [META_BOARD_RIDS_BARE],
                |r| r.get(0),
            )
            .optional()
            .map_err(map_err)?;
        if done.is_some() {
            return Ok(());
        }
        let tx = self.write_tx()?;
        // Eine zweite Verbindung kann inzwischen umgestellt haben.
        let done: Option<String> = tx
            .query_row(
                "SELECT value FROM mail_meta WHERE key = ?1",
                [META_BOARD_RIDS_BARE],
                |r| r.get(0),
            )
            .optional()
            .map_err(map_err)?;
        if done.is_some() {
            return Ok(());
        }
        let old: Vec<(i64, String, String)> = {
            let mut st = tx
                .prepare(
                    "SELECT id, board, remote_id FROM mail_messages \
                     WHERE folder = 'board' AND remote_id LIKE '%@%' ORDER BY id",
                )
                .map_err(map_err)?;
            let rows = st
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .map_err(map_err)?;
            rows.collect::<Result<_, _>>().map_err(map_err)?
        };
        for (id, board, rid) in old {
            let bare = crate::mail::sync::bare_bid(&rid);
            if bare.is_empty() || bare == rid {
                continue;
            }
            let other: Option<i64> = tx
                .query_row(
                    "SELECT id FROM mail_messages WHERE folder = 'board' AND board = ?1 \
                     AND remote_id = ?2 AND id != ?3 AND (own_call, account) = \
                     (SELECT own_call, account FROM mail_messages WHERE id = ?3)",
                    params![board, bare, id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(map_err)?;
            match other {
                None => {
                    tx.execute(
                        "UPDATE mail_messages SET remote_id = ?2 WHERE id = ?1",
                        params![id, bare],
                    )
                    .map_err(map_err)?;
                }
                Some(o) => {
                    // `o` (schon mit BID) bleibt, `id` geht darin auf.
                    tx.execute(
                        "UPDATE mail_messages SET \
                         unread = MIN(unread, (SELECT unread FROM mail_messages WHERE id = ?1)), \
                         deleted = MAX(deleted, (SELECT deleted FROM mail_messages WHERE id = ?1)), \
                         subject = CASE WHEN length((SELECT subject FROM mail_messages \
                             WHERE id = ?1)) > length(subject) \
                             THEN (SELECT subject FROM mail_messages WHERE id = ?1) \
                             ELSE subject END, \
                         lines = CASE WHEN body IS NULL THEN \
                             (SELECT lines FROM mail_messages WHERE id = ?1) ELSE lines END, \
                         encrypted = CASE WHEN body IS NULL THEN \
                             (SELECT encrypted FROM mail_messages WHERE id = ?1) ELSE encrypted END, \
                         body = COALESCE(body, (SELECT body FROM mail_messages WHERE id = ?1)), \
                         raw_headers = CASE WHEN raw_headers = '' THEN \
                             (SELECT raw_headers FROM mail_messages WHERE id = ?1) \
                             ELSE raw_headers END, \
                         raw_body = COALESCE(raw_body, \
                             (SELECT raw_body FROM mail_messages WHERE id = ?1)), \
                         article_no = COALESCE(article_no, \
                             (SELECT article_no FROM mail_messages WHERE id = ?1)) \
                         WHERE id = ?2",
                        params![id, o],
                    )
                    .map_err(map_err)?;
                    tx.execute("DELETE FROM mail_messages WHERE id = ?1", [id])
                        .map_err(map_err)?;
                }
            }
        }
        tx.execute(
            "INSERT OR REPLACE INTO mail_meta (key, value) VALUES (?1, '1')",
            [META_BOARD_RIDS_BARE],
        )
        .map_err(map_err)?;
        tx.commit().map_err(map_err)
    }

    /// Kennung ersetzen (z. B. Ersatzkennung → BID). Schlägt fehl, wenn
    /// (Ordner, Rubrik, Kennung) schon vergeben ist.
    pub fn mail_replace_rid(&self, id: i64, rid: &str) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE mail_messages SET remote_id = ?2 WHERE id = ?1",
                params![id, rid],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Ordnet alle noch nicht zugeordneten Zeilen des Spiegels (`own_call`
    /// leer, Stand bis 0.8.0) dem Rufzeichen `own_call` zu und übernimmt
    /// den letzten Abgleich (`last_sync_ms` → `last_sync_ms:<CALL>`, nur wenn
    /// es dort noch keinen gibt). Wiederholbar; liefert die Zahl der
    /// zugeordneten Zeilen (Mails, Rubriken, Lücken). Ohne Rufzeichen
    /// bleibt alles unangetastet.
    pub fn migrate_mail_to(&self, own_call: &str) -> Result<usize, String> {
        let call = crate::own_calls::base_call(own_call);
        if call.is_empty() {
            return Ok(0);
        }
        let tx = self.write_tx()?;
        let mut n = 0;
        for (table, _) in CALL_TABLES {
            // `OR IGNORE`: gibt es dieselbe Zeile beim Rufzeichen schon,
            // bleibt die alte unzugeordnet (und unsichtbar) liegen.
            n += tx
                .execute(
                    &format!("UPDATE OR IGNORE {table} SET own_call = ?1 WHERE own_call = ''"),
                    [&call],
                )
                .map_err(map_err)?;
        }
        tx.execute(
            "UPDATE mail_meta SET key = ?1 WHERE key = ?2 \
             AND NOT EXISTS (SELECT 1 FROM mail_meta WHERE key = ?1)",
            params![last_sync_key(&call), META_LAST_SYNC],
        )
        .map_err(map_err)?;
        tx.commit().map_err(map_err)?;
        if n > 0 {
            tracing::info!(n, call = %call, "Mail-Spiegel dem Rufzeichen zugeordnet");
        }
        // `OR IGNORE`: Doppelte beim Ziel bleiben unzugeordnet liegen.
        match self.mail_unassigned() {
            Ok(0) => {}
            Ok(left) => tracing::warn!(
                left,
                call = %call,
                "Mail-Zeilen bleiben unzugeordnet (beim Rufzeichen schon vorhanden)"
            ),
            Err(e) => tracing::warn!("Unzugeordnete Mail-Zeilen nicht gezählt: {e}"),
        }
        Ok(n)
    }

    /// Zahl der noch nicht zugeordneten Zeilen des Spiegels (`own_call`
    /// leer) in Mails, Rubriken und Lücken.
    pub fn mail_unassigned(&self) -> Result<usize, String> {
        let mut n = 0;
        for (table, _) in CALL_TABLES {
            let c: i64 = self
                .conn
                .query_row(
                    &format!("SELECT count(*) FROM {table} WHERE own_call = ''"),
                    [],
                    |r| r.get(0),
                )
                .map_err(map_err)?;
            n += c as usize;
        }
        Ok(n)
    }

    /// Gemerktes Ziel der Zuordnung unzugeordneter Zeilen (ohne zu merken).
    pub fn mail_migration_owner_stored(&self) -> Result<Option<String>, String> {
        let stored: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM mail_meta WHERE key = ?1",
                [META_MIGRATION_OWNER],
                |r| r.get(0),
            )
            .optional()
            .map_err(map_err)?;
        Ok(stored.filter(|o| !o.is_empty()))
    }

    /// Ziel der Zuordnung unzugeordneter Zeilen: einmal gemerkt (app-weit in
    /// `mail_meta`). Ist schon eins gemerkt, gilt es; sonst wird `candidate`
    /// (Grundrufzeichen) gemerkt und geliefert. Ohne beides `None`.
    pub fn mail_migration_owner(&self, candidate: &str) -> Result<Option<String>, String> {
        let tx = self.write_tx()?;
        let stored: Option<String> = tx
            .query_row(
                "SELECT value FROM mail_meta WHERE key = ?1",
                [META_MIGRATION_OWNER],
                |r| r.get(0),
            )
            .optional()
            .map_err(map_err)?;
        if let Some(owner) = stored.filter(|o| !o.is_empty()) {
            return Ok(Some(owner));
        }
        let call = crate::own_calls::base_call(candidate);
        if call.is_empty() {
            return Ok(None);
        }
        tx.execute(
            "INSERT OR REPLACE INTO mail_meta (key, value) VALUES (?1, ?2)",
            [META_MIGRATION_OWNER, &call],
        )
        .map_err(map_err)?;
        tx.commit().map_err(map_err)?;
        Ok(Some(call))
    }

    /// Zahl der Mails (ohne lokal gelöschte) des Rufzeichens `own_call`.
    pub fn mail_count_call(&self, own_call: &str) -> Result<usize, String> {
        let call = crate::own_calls::base_call(own_call);
        if call.is_empty() {
            return Ok(0);
        }
        let n: i64 = self
            .conn
            .query_row(
                "SELECT count(*) FROM mail_messages WHERE own_call = ?1 AND deleted = 0",
                [&call],
                |r| r.get(0),
            )
            .map_err(map_err)?;
        Ok(n as usize)
    }

    /// Löscht den ganzen Spiegel des Rufzeichens `own_call` (Mails, Rubriken
    /// samt Abo, Lücken, letzter Abgleich) in einer Transaktion; liefert die
    /// Zahl der Mails wie [`Store::mail_count_call`].
    pub fn mail_delete_call(&self, own_call: &str) -> Result<usize, String> {
        let call = crate::own_calls::base_call(own_call);
        if call.is_empty() {
            return Ok(0);
        }
        let tx = self.write_tx()?;
        let n: i64 = tx
            .query_row(
                "SELECT count(*) FROM mail_messages WHERE own_call = ?1 AND deleted = 0",
                [&call],
                |r| r.get(0),
            )
            .map_err(map_err)?;
        for (table, _) in CALL_TABLES {
            tx.execute(&format!("DELETE FROM {table} WHERE own_call = ?1"), [&call])
                .map_err(map_err)?;
        }
        for key in [
            last_sync_key(&call),
            radio_box_key(&call),
            radio_high_key(&call),
            super::winlink_scope::winlink_sync_key(&call),
        ] {
            tx.execute("DELETE FROM mail_meta WHERE key = ?1", [key])
                .map_err(map_err)?;
        }
        tx.commit().map_err(map_err)?;
        Ok(n as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn new(folder: MailFolder, board: &str, rid: &str) -> NewMail {
        NewMail {
            folder,
            board: board.into(),
            remote_id: rid.into(),
            article_no: None,
            radio_no: None,
            from_addr: "OE2XZR@OE2XZR.AUT.EU".into(),
            to_addr: "OE2WAO".into(),
            subject: "Hallo Welt".into(),
            date_ms: Some(1_000),
            size: 10,
            lines: 1,
            body: Some("Text".into()),
            raw_headers: "From: x\r\n".into(),
            unread: true,
            raw: None,
        }
    }

    fn gap_pairs(s: &Store, board: &str) -> Vec<(i64, i64)> {
        s.mail_of("OE2WAO")
            .gaps(board)
            .unwrap()
            .iter()
            .map(|g| (g.lo, g.hi))
            .collect()
    }

    #[test]
    fn gap_add_merges() {
        let s = Store::open_memory().unwrap();
        s.mail_of("OE2WAO").gap_add("B", 10, 20).unwrap();
        s.mail_of("OE2WAO").gap_add("B", 21, 30).unwrap();
        assert_eq!(gap_pairs(&s, "B"), vec![(10, 30)]);
        s.mail_of("OE2WAO").gap_add("B", 5, 12).unwrap();
        s.mail_of("OE2WAO").gap_add("B", 50, 60).unwrap();
        s.mail_of("OE2WAO").gap_add("B", 25, 28).unwrap();
        assert_eq!(gap_pairs(&s, "B"), vec![(5, 30), (50, 60)]);
        assert!(s.mail_of("OE2WAO").gaps("X").unwrap().is_empty());
        // want einer verschmolzenen Lücke: das größte
        s.mail_of("OE2WAO").gap_want("B", 50, 2).unwrap();
        s.mail_of("OE2WAO").gap_add("B", 61, 70).unwrap();
        let g = s.mail_of("OE2WAO").gaps("B").unwrap();
        assert_eq!((g[1].lo, g[1].hi, g[1].want), (50, 70, 2));
        assert_eq!(s.mail_of("OE2WAO").gaps_wanted().unwrap().len(), 1);
    }

    #[test]
    fn gap_fill_splits() {
        let s = Store::open_memory().unwrap();
        s.mail_of("OE2WAO").gap_add("B", 10, 30).unwrap();
        s.mail_of("OE2WAO").gap_fill("B", 15, 17).unwrap();
        assert_eq!(gap_pairs(&s, "B"), vec![(10, 14), (18, 30)]);
        s.mail_of("OE2WAO").gap_fill("B", 1, 12).unwrap();
        assert_eq!(gap_pairs(&s, "B"), vec![(13, 14), (18, 30)]);
        s.mail_of("OE2WAO").gap_fill("B", 13, 30).unwrap();
        assert!(gap_pairs(&s, "B").is_empty());
    }

    #[test]
    fn fetch_pending_lists_only_bodyless() {
        let s = Store::open_memory().unwrap();
        let mut a = new(MailFolder::Inbox, "", "a");
        a.body = None;
        let a = s.mail_of("OE2WAO").insert(&a).unwrap().unwrap();
        let b = s
            .mail_of("OE2WAO")
            .insert(&new(MailFolder::Inbox, "", "b"))
            .unwrap()
            .unwrap();
        let mut c = new(MailFolder::Inbox, "", "c");
        c.body = None;
        let c = s.mail_of("OE2WAO").insert(&c).unwrap().unwrap();
        for id in [a, b, c] {
            s.mail_set_fetch_pending(id, true).unwrap();
        }
        s.mail_delete_local(c).unwrap();
        let l = s.mail_of("OE2WAO").fetch_pending().unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].id, a);
        assert!(l[0].fetch_pending);
        s.mail_set_fetch_pending(a, false).unwrap();
        assert!(s.mail_of("OE2WAO").fetch_pending().unwrap().is_empty());
        assert!(!s.mail_get(a).unwrap().unwrap().fetch_pending);
    }

    /// UTC `dd.mm.yy hh:mm` als ms.
    fn utc(s: &str) -> i64 {
        chrono::NaiveDateTime::parse_from_str(s, "%d.%m.%y %H:%M")
            .unwrap()
            .and_utc()
            .timestamp_millis()
    }

    #[test]
    fn merge_inbox_titles_like_own_inbox() {
        // Fälle aus dem eigenen Bestand (05.12.2026): Funk-Titel ohne Text
        // neben derselben Mail aus POP3.
        let s = Store::open_memory().unwrap();
        let pop = |rid: &str, from: &str, subj: &str, at: &str, lines: i64| {
            let mut m = new(MailFolder::Inbox, "", rid);
            m.from_addr = format!("<{from}@oe2xzr.#oe2.aut.eu>");
            m.subject = subj.into();
            m.date_ms = Some(utc(at));
            m.lines = lines;
            s.mail_of("OE2WAO").insert(&m).unwrap().unwrap()
        };
        let title = |n: i64, from: &str, subj: &str, at: &str, lines: i64| {
            let mut m = new(MailFolder::Inbox, "", &format!("OE2WAO#{n}"));
            m.from_addr = from.into();
            m.subject = subj.into();
            m.date_ms = Some(utc(at));
            m.lines = lines;
            m.body = None;
            m.article_no = Some(n);
            s.mail_of("OE2WAO").insert(&m).unwrap().unwrap()
        };
        let sys = pop(
            "14XOE2XZR001",
            "oe2xzr",
            "Monthly sysinfo from OE2XZR",
            "01.04.23 00:00",
            76,
        );
        let t94 = title(
            94,
            "OE2XZR",
            "Monthly sysinfo from OE2XZR",
            "01.04.23 00:00",
            74,
        );
        let pr = pop(
            "O9XOE7XLR003",
            "oe7zyu",
            "PR Box OE7XLR8 SF",
            "24.09.23 09:23",
            20,
        );
        title(95, "OE7ZYU", "PR Box OE7XLR8 SF", "24.09.23 09:24", 22);
        let fwd = pop(
            "21339N2MH",
            "n2mh",
            "Re: OE2XZR - HAMNET Indexserver - Update",
            "29.03.26 19:06",
            61,
        );
        title(
            106,
            "N2MH",
            "Re: OE2XZR - HAMNET Indexserver",
            "31.03.26 19:33",
            60,
        );
        let bin = pop("QB[OE2XZR018", "oe2wao", "test", "26.11.26 10:47", 213);
        let t115 = title(115, "OE2WAO", "(BIN) test", "26.11.26 10:47", 0);
        s.mail_set_fetch_pending(t115, true).unwrap();
        // Zwei mögliche Mails für die lockere Regel: Titel bleibt.
        pop("A1", "oe1abc", "Hallo", "01.12.26 08:00", 5);
        pop("A2", "oe1abc", "Hallo", "02.12.26 09:00", 5);
        let amb = title(124, "OE1ABC", "Hallo", "03.12.26 10:00", 5);

        assert_eq!(s.mail_of("OE2WAO").merge_inbox_titles().unwrap(), 4);
        assert!(s.mail_get(t94).unwrap().is_none());
        assert_eq!(s.mail_get(sys).unwrap().unwrap().article_no, Some(94));
        assert_eq!(s.mail_get(pr).unwrap().unwrap().article_no, Some(95));
        assert_eq!(s.mail_get(fwd).unwrap().unwrap().article_no, Some(106));
        // Angeforderter Titel: die Mail übernimmt seine Zeilennummer.
        assert!(s.mail_get(bin).unwrap().is_none());
        let m = s.mail_get_visible(t115).unwrap().unwrap();
        assert_eq!(
            (m.remote_id.as_str(), m.article_no),
            ("QB[OE2XZR018", Some(115))
        );
        assert!(m.body.is_some());
        assert!(
            s.mail_get(amb).unwrap().is_some(),
            "nicht eindeutig: bleibt"
        );
        assert_eq!(s.mail_of("OE2WAO").merge_inbox_titles().unwrap(), 0);
        // Fertig gelöschte Mail nimmt keinen Titel auf; eine nach dem
        // Eingang in der Box datierte Mail auch nicht.
        let gone = pop("G1", "oe3xyz", "Weg", "01.12.26 08:00", 5);
        s.mail_delete_local(gone).unwrap();
        s.mail_delete_done(gone).unwrap();
        let t_gone = title(125, "OE3XYZ", "Weg", "01.12.26 08:00", 5);
        pop("L1", "oe4xyz", "Spaet", "03.12.26 08:00", 5);
        let t_late = title(126, "OE4XYZ", "Spaet", "01.12.26 08:00", 5);
        assert_eq!(s.mail_of("OE2WAO").merge_inbox_titles().unwrap(), 0);
        assert!(s.mail_get(t_gone).unwrap().is_some());
        assert!(s.mail_get(t_late).unwrap().is_some());
    }

    #[test]
    fn find_listed_matches_truncated_subject_and_lines_tolerance() {
        let s = Store::open_memory().unwrap();
        let mut m = new(MailFolder::Inbox, "", "r1");
        m.from_addr = "\"Mike\" <oe5zyx@oe2xzr.#OE2.AUT.EU>".into();
        m.subject = "Treffen am Samstag im Funkheim".into();
        // 2026-12-05 14:30:00 UTC
        m.date_ms = Some(1_796_481_000_000);
        m.lines = 12;
        let id = s.mail_of("OE2WAO").insert(&m).unwrap().unwrap();
        let find = |from: &str, day, time, subj: &str, lines| {
            s.mail_of("OE2WAO")
                .find_listed(MailFolder::Inbox, "", from, day, time, subj, lines)
                .unwrap()
        };
        assert_eq!(
            find(
                "OE5ZYX",
                (5, 12, 2026),
                Some((14, 30)),
                "Treffen am Sams  ",
                12
            ),
            Some(id)
        );
        assert_eq!(
            find("OE5ZYX@OE2XZR", (5, 12, 2026), None, "Treffen", 13),
            Some(id)
        );
        assert_eq!(find("oe5zyx", (5, 12, 2026), None, "Treffen", 11), Some(id));
        // POP3 zählt bis zu 3 Zeilen anders als die Liste (Bestand: ±2).
        assert_eq!(find("OE5ZYX", (5, 12, 2026), None, "Treffen", 10), Some(id));
        assert_eq!(find("OE5ZYX", (5, 12, 2026), None, "Treffen", 15), Some(id));
        assert_eq!(find("OE5ZYX", (5, 12, 2026), None, "Treffen", 16), None);
        // Mit Uhrzeit (eigenes Fach) zählt die Zeilenzahl nicht: Absender,
        // Betreff und Zeitpunkt genügen (Box: 14, gespeichert 10 Zeilen).
        assert_eq!(
            find("OE5ZYX", (5, 12, 2026), Some((14, 30)), "Treffen", 40),
            Some(id)
        );
        assert_eq!(
            find("OE5ZYX", (5, 12, 2026), Some((14, 30)), "Anderes", 12),
            None
        );
        // Leerer Listentitel: Zeilenzahl zählt weiter (sonst passte jede Mail).
        assert_eq!(find("OE5ZYX", (5, 12, 2026), Some((14, 30)), "", 40), None);
        assert_eq!(find("OE5OEX", (5, 12, 2026), None, "Treffen", 12), None);
        assert_eq!(find("OE5ZYX", (6, 12, 2026), None, "Treffen", 12), None);
        // Eine Minute Abweichung (Bestand: 09:23/09:24), zwei nicht.
        assert_eq!(
            find("OE5ZYX", (5, 12, 2026), Some((14, 31)), "Treffen", 12),
            Some(id)
        );
        assert_eq!(
            find("OE5ZYX", (5, 12, 2026), Some((14, 32)), "Treffen", 12),
            None
        );
        // Binärmail: Liste „(BIN) …“ mit 0 Zeilen.
        assert_eq!(
            find(
                "OE5ZYX",
                (5, 12, 2026),
                Some((14, 30)),
                "(BIN) Treffen am",
                0
            ),
            Some(id)
        );
        assert_eq!(find("OE5ZYX", (5, 12, 2026), None, "treffen", 12), None);
        assert_eq!(find("OE5ZYX", (5, 12, 2026), None, "Anderes", 12), None);
        assert_eq!(
            s.mail_of("OE2WAO")
                .find_listed(
                    MailFolder::Outbox,
                    "",
                    "OE5ZYX",
                    (5, 12, 2026),
                    None,
                    "T",
                    12
                )
                .unwrap(),
            None
        );
    }

    #[test]
    fn article_numbers_and_replace_rid() {
        let s = Store::open_memory().unwrap();
        assert_eq!(
            s.mail_of("OE2WAO")
                .max_article(MailFolder::Board, "B")
                .unwrap(),
            None
        );
        let a = s
            .mail_of("OE2WAO")
            .insert(&new(MailFolder::Board, "B", "ra"))
            .unwrap()
            .unwrap();
        let b = s
            .mail_of("OE2WAO")
            .insert(&new(MailFolder::Board, "B", "rb"))
            .unwrap()
            .unwrap();
        s.mail_set_article_no(a, 7).unwrap();
        s.mail_set_article_no(b, 9).unwrap();
        assert_eq!(
            s.mail_of("OE2WAO")
                .max_article(MailFolder::Board, "B")
                .unwrap(),
            Some(9)
        );
        assert_eq!(
            s.mail_of("OE2WAO")
                .max_article(MailFolder::Inbox, "B")
                .unwrap(),
            None
        );
        s.mail_replace_rid(a, "BID1").unwrap();
        assert_eq!(s.mail_get(a).unwrap().unwrap().remote_id, "BID1");
        // schon vergeben: Fehler, nichts geändert
        assert!(s.mail_replace_rid(b, "BID1").is_err());
        assert_eq!(s.mail_get(b).unwrap().unwrap().remote_id, "rb");
        assert_eq!(
            s.mail_of("OE2WAO")
                .find_article(MailFolder::Board, "B", 9)
                .unwrap(),
            Some(b)
        );
        assert_eq!(
            s.mail_of("OE2WAO")
                .find_article(MailFolder::Board, "B", 8)
                .unwrap(),
            None
        );
        assert_eq!(
            s.mail_of("OE2WAO")
                .find_rid(MailFolder::Board, "B", "BID1")
                .unwrap(),
            Some(a)
        );
        s.mail_clear_article_no(b).unwrap();
        assert_eq!(s.mail_get(b).unwrap().unwrap().article_no, None);
    }

    #[test]
    fn adopt_rid_replaces_or_merges() {
        let s = Store::open_memory().unwrap();
        let a = s
            .mail_of("OE2WAO")
            .insert(&new(MailFolder::Inbox, "", "OE2WAO#3"))
            .unwrap()
            .unwrap();
        assert_eq!(s.mail_adopt_rid(a, "MID3").unwrap(), a);
        assert_eq!(s.mail_get(a).unwrap().unwrap().remote_id, "MID3");
        // Doppelte: Titel ohne Text, Nummer 4; vorhandene ohne Text und Nummer
        let mut t = new(MailFolder::Inbox, "", "OE2WAO#4");
        t.body = None;
        t.article_no = Some(4);
        let title = s.mail_of("OE2WAO").insert(&t).unwrap().unwrap();
        let mut o = new(MailFolder::Inbox, "", "MID4");
        o.body = None;
        o.raw_headers = String::new();
        let other = s.mail_of("OE2WAO").insert(&o).unwrap().unwrap();
        s.mail_set_article(title, "Inhalt\nZwei", "MID : MID4")
            .unwrap();
        assert_eq!(s.mail_adopt_rid(title, "MID4").unwrap(), title);
        assert!(s.mail_get(other).unwrap().is_none(), "eine Zeile bleibt");
        let m = s.mail_get_visible(title).unwrap().unwrap();
        assert_eq!(m.remote_id, "MID4");
        assert_eq!(m.body.as_deref(), Some("Inhalt\nZwei"));
        assert_eq!(m.lines, 2);
        assert_eq!(m.article_no, Some(4));
        assert_eq!(s.mail_raw_headers(title).unwrap().unwrap(), "MID : MID4");
        // gleiche Kennung in anderem Ordner stört nicht
        let sent = s
            .mail_of("OE2WAO")
            .insert(&new(MailFolder::Sent, "", "X"))
            .unwrap()
            .unwrap();
        assert_eq!(s.mail_adopt_rid(sent, "MID4").unwrap(), sent);
    }

    #[test]
    fn adopt_rid_keeps_visible_row_over_locally_deleted() {
        let s = Store::open_memory().unwrap();
        // Rubrik: Beitrag lokal gelöscht (Marke), derselbe als neuer Titel
        // über Funk, Inhalt angefordert und geholt.
        let gone = s
            .mail_of("OE2WAO")
            .insert(&new(MailFolder::Board, "B", "BID7"))
            .unwrap()
            .unwrap();
        s.mail_delete_local(gone).unwrap();
        let mut t = new(MailFolder::Board, "B", "B#7");
        t.body = None;
        t.article_no = Some(7);
        let title = s.mail_of("OE2WAO").insert(&t).unwrap().unwrap();
        s.mail_set_article(title, "Inhalt", "BID : BID7").unwrap();
        assert_eq!(s.mail_adopt_rid(title, "BID7").unwrap(), title);
        assert!(s.mail_get(gone).unwrap().is_none());
        let m = s.mail_get_visible(title).unwrap().unwrap();
        assert_eq!(m.remote_id, "BID7");
        assert_eq!(m.body.as_deref(), Some("Inhalt"));
        assert_eq!(m.article_no, Some(7));
        // Posteingang mit ausstehendem Löschen in der Box: auch hier gewinnt
        // die angeforderte, sichtbare Zeile (sonst „Mail nicht gefunden“);
        // das ausstehende Löschen entfällt, die Mail ist wieder da.
        let pend = s
            .mail_of("OE2WAO")
            .insert(&new(MailFolder::Inbox, "", "MID8"))
            .unwrap()
            .unwrap();
        s.mail_delete_local(pend).unwrap();
        let mut t = new(MailFolder::Inbox, "", "OE2WAO#8");
        t.body = None;
        let title = s.mail_of("OE2WAO").insert(&t).unwrap().unwrap();
        assert_eq!(s.mail_adopt_rid(title, "MID8").unwrap(), title);
        assert!(s.mail_get(pend).unwrap().is_none());
        let m = s.mail_get_visible(title).unwrap().unwrap();
        assert_eq!(m.remote_id, "MID8");
        assert!(!m.delete_pending);
        assert!(s.mail_of("OE2WAO").pending_deletes().unwrap().is_empty());
    }

    #[test]
    fn group_rename_merges_into_existing() {
        let s = Store::open_memory().unwrap();
        // einfache Umbenennung
        s.mail_of("OE2WAO").subscribe("OLD", true, 10, 5).unwrap();
        s.mail_of("OE2WAO").group_set_last("OLD", 40).unwrap();
        let m1 = s
            .mail_of("OE2WAO")
            .insert(&new(MailFolder::Board, "OLD", "r1"))
            .unwrap()
            .unwrap();
        s.mail_of("OE2WAO").gap_add("OLD", 1, 5).unwrap();
        s.mail_of("OE2WAO").group_rename("OLD", "NEW").unwrap();
        let g = s.mail_of("OE2WAO").groups().unwrap();
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].name, "NEW");
        assert!(g[0].subscribed);
        assert_eq!(s.mail_get(m1).unwrap().unwrap().board, "NEW");
        assert_eq!(gap_pairs(&s, "NEW"), vec![(1, 5)]);
        assert!(s.mail_of("OE2WAO").gaps("OLD").unwrap().is_empty());
        // Zusammenführen
        s.mail_of("OE2WAO").subscribe("OLD", true, 10, 77).unwrap();
        s.mail_of("OE2WAO").group_set_last("OLD", 60).unwrap();
        s.mail_of("OE2WAO").group_set_last("NEW", 40).unwrap();
        s.mail_of("OE2WAO").subscribe("NEW", false, 99, 6).unwrap();
        s.mail_of("OE2WAO").subscribe("OLD", true, 10, 5).unwrap();
        let m2 = s
            .mail_of("OE2WAO")
            .insert(&new(MailFolder::Board, "OLD", "r2"))
            .unwrap()
            .unwrap();
        // gleiche Kennung wie m1 in NEW: Doppelte wird verworfen
        let dup = s
            .mail_of("OE2WAO")
            .insert(&new(MailFolder::Board, "OLD", "r1"))
            .unwrap()
            .unwrap();
        s.mail_of("OE2WAO").gap_add("OLD", 6, 9).unwrap();
        s.mail_of("OE2WAO").group_rename("OLD", "NEW").unwrap();
        let g = s.mail_of("OE2WAO").groups().unwrap();
        assert_eq!(g.len(), 1);
        assert!(g[0].subscribed);
        assert_eq!(g[0].last_article, 60);
        assert_eq!(g[0].max_age_days, 99);
        assert_eq!(g[0].since_ms, 77);
        assert_eq!(s.mail_get(m2).unwrap().unwrap().board, "NEW");
        assert!(s.mail_get(dup).unwrap().is_none());
        assert!(s.mail_get(m1).unwrap().is_some());
        assert_eq!(gap_pairs(&s, "NEW"), vec![(1, 9)]);
    }

    #[test]
    fn group_rename_without_old_group_row() {
        let s = Store::open_memory().unwrap();
        s.mail_of("OE2WAO").subscribe("NEW", true, 20, 3).unwrap();
        s.mail_of("OE2WAO").group_set_last("NEW", 8).unwrap();
        let m = s
            .mail_of("OE2WAO")
            .insert(&new(MailFolder::Board, "OLD", "r1"))
            .unwrap()
            .unwrap();
        s.mail_of("OE2WAO").gap_add("OLD", 4, 6).unwrap();
        s.mail_of("OE2WAO").group_rename("OLD", "NEW").unwrap();
        assert_eq!(s.mail_get(m).unwrap().unwrap().board, "NEW");
        assert_eq!(gap_pairs(&s, "NEW"), vec![(4, 6)]);
        assert!(s.mail_of("OE2WAO").gaps("OLD").unwrap().is_empty());
        let g = s.mail_of("OE2WAO").groups().unwrap();
        assert_eq!(g.len(), 1);
        assert!(g[0].subscribed);
        assert_eq!(
            (g[0].last_article, g[0].max_age_days, g[0].since_ms),
            (8, 20, 3)
        );
    }

    #[test]
    fn raw_body_roundtrip_all_bytes() {
        let s = Store::open_memory().unwrap();
        let id = s
            .mail_of("OE2WAO")
            .insert(&new(MailFolder::Inbox, "", "r1"))
            .unwrap()
            .unwrap();
        assert_eq!(s.mail_raw(id).unwrap(), None);
        let all: Vec<u8> = (0..=255u8).collect();
        s.mail_set_raw(id, &all).unwrap();
        assert_eq!(s.mail_raw(id).unwrap(), Some(all.clone()));
        // Text bleibt unberührt
        assert_eq!(
            s.mail_get(id).unwrap().unwrap().body.as_deref(),
            Some("Text")
        );
        // gleich beim Anlegen
        let mut m = new(MailFolder::Inbox, "", "r2");
        m.raw = Some(all.clone());
        let id2 = s.mail_of("OE2WAO").insert(&m).unwrap().unwrap();
        assert_eq!(s.mail_raw(id2).unwrap(), Some(all));
        assert_eq!(s.mail_raw(9999).unwrap(), None);
    }

    #[test]
    fn attachment_flag_view_and_data() {
        let s = Store::open_memory().unwrap();
        let plain = s
            .mail_of("OE2WAO")
            .insert(&new(MailFolder::Inbox, "", "a1"))
            .unwrap()
            .unwrap();
        let mut m = new(MailFolder::Inbox, "", "a2");
        m.raw_headers =
            "MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"--7\"".into();
        m.body = Some(
            "----7\nContent-Type: text/plain\n\nHallo\n----7\nContent-Type: application/x-binary\n  \
             name=\"a.bin\"\nContent-Transfer-Encoding: base64\n\nAAEC\n----7--\n"
                .into(),
        );
        let att = s.mail_of("OE2WAO").insert(&m).unwrap().unwrap();
        let list = s
            .mail_of("OE2WAO")
            .list(MailFolder::Inbox, "", "", 10)
            .unwrap();
        let flag = |id: i64| list.iter().find(|m| m.id == id).unwrap().has_attachment;
        assert!(!flag(plain));
        assert!(flag(att));
        let v = s.mail_view(att).unwrap().unwrap();
        assert_eq!(v.body.as_deref(), Some("Hallo\n"));
        assert_eq!(v.attachments.len(), 1);
        assert_eq!(v.attachments[0].name, "a.bin");
        // Gespeichert bleibt die ganze Mail.
        assert!(s
            .mail_get(att)
            .unwrap()
            .unwrap()
            .body
            .unwrap()
            .contains("AAEC"));
        let (a, data) = s.mail_attachment(att, 0).unwrap().unwrap();
        assert_eq!((a.size, data), (3, vec![0, 1, 2]));
        assert!(s.mail_attachment(att, 1).unwrap().is_none());
        assert!(s.mail_attachment(plain, 0).unwrap().is_none());
        let v = s.mail_view(plain).unwrap().unwrap();
        assert_eq!(v.body.as_deref(), Some("Text"));
        assert!(v.attachments.is_empty());
        s.mail_delete_local(att).unwrap();
        assert!(s.mail_view(att).unwrap().is_none());
        assert!(s.mail_attachment(att, 0).unwrap().is_none());
    }

    #[test]
    fn has_raw_flag_in_list_and_get() {
        let s = Store::open_memory().unwrap();
        let plain = s
            .mail_of("OE2WAO")
            .insert(&new(MailFolder::Inbox, "", "p1"))
            .unwrap()
            .unwrap();
        let mut m = new(MailFolder::Inbox, "", "p2");
        m.raw = Some(b" go_7+. \xb0\xb1\xb2".to_vec());
        let raw = s.mail_of("OE2WAO").insert(&m).unwrap().unwrap();
        let list = s
            .mail_of("OE2WAO")
            .list(MailFolder::Inbox, "", "", 10)
            .unwrap();
        let flag = |id: i64| list.iter().find(|m| m.id == id).unwrap().has_raw;
        assert!(!flag(plain));
        assert!(flag(raw));
        assert!(!s.mail_get(plain).unwrap().unwrap().has_raw);
        assert!(s.mail_get_visible(raw).unwrap().unwrap().has_raw);
        // JSON-Feld
        let j = serde_json::to_value(s.mail_get(raw).unwrap().unwrap()).unwrap();
        assert_eq!(j["has_raw"], serde_json::Value::Bool(true));
        // nachträglich gesetzt (Rubrik-Artikel)
        s.mail_set_raw(plain, b"x").unwrap();
        assert!(s.mail_get(plain).unwrap().unwrap().has_raw);
    }

    #[test]
    fn article_headers_mark_all_read_and_last_dist() {
        let s = Store::open_memory().unwrap();
        let mut b = new(MailFolder::Board, "ampr.bbs.oevsv", "a1");
        b.body = None;
        b.raw_headers = String::new();
        let id = s.mail_of("OE2WAO").insert(&b).unwrap().unwrap();
        assert_eq!(s.mail_raw_headers(id).unwrap().as_deref(), Some(""));
        s.mail_set_article(id, "Zeile 1\nZeile 2", "From: oe5xyz@oe5xbl\r\n")
            .unwrap();
        let m = s.mail_get(id).unwrap().unwrap();
        assert_eq!(m.body.as_deref(), Some("Zeile 1\nZeile 2"));
        assert_eq!(m.lines, 2);
        assert_eq!(
            s.mail_raw_headers(id).unwrap().as_deref(),
            Some("From: oe5xyz@oe5xbl\r\n")
        );
        assert_eq!(s.mail_raw_headers(9999).unwrap(), None);

        // Alle als gelesen: nur dieser Ordner bzw. diese Rubrik.
        s.mail_of("OE2WAO")
            .insert(&new(MailFolder::Board, "ampr.bbs.oevsv", "a2"))
            .unwrap();
        s.mail_of("OE2WAO")
            .insert(&new(MailFolder::Board, "ampr.bbs.dx", "a3"))
            .unwrap();
        s.mail_of("OE2WAO")
            .insert(&new(MailFolder::Inbox, "", "i1"))
            .unwrap();
        assert_eq!(
            s.mail_of("OE2WAO")
                .mark_all_read(MailFolder::Board, "ampr.bbs.oevsv")
                .unwrap(),
            2
        );
        let c = s.mail_of("OE2WAO").counts().unwrap();
        assert_eq!(c.inbox_unread, 1);
        assert_eq!(
            s.mail_of("OE2WAO")
                .mark_all_read(MailFolder::Inbox, "")
                .unwrap(),
            1,
            "Posteingang getrennt"
        );
        assert!(
            s.mail_of("OE2WAO")
                .list(MailFolder::Board, "ampr.bbs.dx", "", 10)
                .unwrap()[0]
                .unread,
            "andere Rubrik bleibt ungelesen"
        );

        // Letzter Verteiler je Rubrik aus Gesendet/Postausgang.
        assert_eq!(s.mail_of("OE2WAO").last_dist("OEVSV").unwrap(), None);
        s.mail_of("OE2WAO")
            .queue("OE5XYZ @ OE5XBL", "x", "")
            .unwrap();
        s.mail_of("OE2WAO").queue("oevsv @ oe2", "x", "").unwrap();
        s.mail_of("OE2WAO").queue("DX@WW", "x", "").unwrap();
        assert_eq!(
            s.mail_of("OE2WAO").last_dist("OEVSV").unwrap().as_deref(),
            Some("OE2")
        );
        assert_eq!(
            s.mail_of("OE2WAO").last_dist("dx").unwrap().as_deref(),
            Some("WW")
        );
        assert_eq!(s.mail_of("OE2WAO").last_dist("OE").unwrap(), None);
    }

    #[test]
    fn insert_duplicate_is_none_and_list_hides_body() {
        let s = Store::open_memory().unwrap();
        let id = s
            .mail_of("OE2WAO")
            .insert(&new(MailFolder::Inbox, "", "u1"))
            .unwrap();
        assert!(id.is_some());
        assert_eq!(
            s.mail_of("OE2WAO")
                .insert(&new(MailFolder::Inbox, "", "u1"))
                .unwrap(),
            None
        );
        // Gleiche Kennung in anderer Rubrik ist erlaubt.
        assert!(s
            .mail_of("OE2WAO")
            .insert(&new(MailFolder::Board, "oe.test", "u1"))
            .unwrap()
            .is_some());
        let l = s
            .mail_of("OE2WAO")
            .list(MailFolder::Inbox, "", "", 10)
            .unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].body, None);
        assert!(l[0].unread);
        let m = s.mail_get(id.unwrap()).unwrap().unwrap();
        assert_eq!(m.body.as_deref(), Some("Text"));
        assert_eq!(m.folder, MailFolder::Inbox);
        assert!(s.mail_get(9999).unwrap().is_none());
    }

    #[test]
    fn list_sorts_newest_first_and_filters() {
        let s = Store::open_memory().unwrap();
        for (rid, from, subj, date) in [
            ("a", "DL1ABC", "Treffen", Some(1_000)),
            ("b", "OE5XYZ", "Rundspruch", Some(3_000)),
            ("c", "OE2ABC", "100% sicher_", Some(2_000)),
        ] {
            let mut m = new(MailFolder::Inbox, "", rid);
            m.from_addr = from.into();
            m.subject = subj.into();
            m.date_ms = date;
            s.mail_of("OE2WAO").insert(&m).unwrap();
        }
        let ids = |f: &str| -> Vec<String> {
            s.mail_of("OE2WAO")
                .list(MailFolder::Inbox, "", f, 10)
                .unwrap()
                .into_iter()
                .map(|m| m.remote_id)
                .collect()
        };
        assert_eq!(ids(""), ["b", "c", "a"]);
        assert_eq!(ids("dl1"), ["a"]);
        assert_eq!(ids("RUNDS"), ["b"]);
        assert_eq!(ids("100%"), ["c"]);
        assert_eq!(ids("%"), ["c"], "Prozentzeichen ist kein Platzhalter");
        assert_eq!(ids("_"), ["c"]);
        assert!(ids("zzz").is_empty());
        assert_eq!(
            s.mail_of("OE2WAO")
                .list(MailFolder::Inbox, "", "", 2)
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn list_without_date_uses_created() {
        let s = Store::open_memory().unwrap();
        let mut m = new(MailFolder::Inbox, "", "old");
        m.date_ms = Some(5);
        s.mail_of("OE2WAO").insert(&m).unwrap();
        let mut m = new(MailFolder::Inbox, "", "nodate");
        m.date_ms = None;
        s.mail_of("OE2WAO").insert(&m).unwrap();
        let l = s
            .mail_of("OE2WAO")
            .list(MailFolder::Inbox, "", "", 10)
            .unwrap();
        assert_eq!(l[0].remote_id, "nodate", "created_ms (jetzt) ist neuer");
    }

    #[test]
    fn delete_local_per_folder() {
        let s = Store::open_memory().unwrap();
        let inbox = s
            .mail_of("OE2WAO")
            .insert(&new(MailFolder::Inbox, "", "u1"))
            .unwrap()
            .unwrap();
        let board = s
            .mail_of("OE2WAO")
            .insert(&new(MailFolder::Board, "oe.test", "b1"))
            .unwrap()
            .unwrap();
        let sent = s
            .mail_of("OE2WAO")
            .insert(&new(MailFolder::Sent, "", "s1"))
            .unwrap()
            .unwrap();
        let out = s
            .mail_of("OE2WAO")
            .queue("DL1ABC", "Betreff", "Zeile1\nZeile2")
            .unwrap();
        for id in [inbox, board, sent, out] {
            s.mail_delete_local(id).unwrap();
        }
        s.mail_delete_local(424_242).unwrap();
        assert!(s
            .mail_of("OE2WAO")
            .list(MailFolder::Inbox, "", "", 10)
            .unwrap()
            .is_empty());
        assert!(s
            .mail_of("OE2WAO")
            .list(MailFolder::Board, "oe.test", "", 10)
            .unwrap()
            .is_empty());
        assert!(s
            .mail_of("OE2WAO")
            .list(MailFolder::Sent, "", "", 10)
            .unwrap()
            .is_empty());
        assert!(s.mail_get(out).unwrap().is_none(), "Postausgang: Zeile weg");
        assert_eq!(
            s.mail_of("OE2WAO").pending_deletes().unwrap(),
            vec![(inbox, "u1".to_string())]
        );
        s.mail_delete_done(inbox).unwrap();
        assert!(s.mail_of("OE2WAO").pending_deletes().unwrap().is_empty());
        // Gelöschte bleiben als bekannte Kennung (kein erneutes Holen).
        assert!(s
            .mail_of("OE2WAO")
            .known_ids(MailFolder::Inbox, "")
            .unwrap()
            .contains("u1"));
        assert!(s
            .mail_of("OE2WAO")
            .known_ids(MailFolder::Board, "oe.test")
            .unwrap()
            .contains("b1"));
        assert_eq!(
            s.mail_of("OE2WAO")
                .insert(&new(MailFolder::Inbox, "", "u1"))
                .unwrap(),
            None
        );
        assert!(
            !s.mail_of("OE2WAO").inbox_empty().unwrap(),
            "auch gelöschte zählen"
        );
    }

    #[test]
    fn gone_and_read_flags() {
        let s = Store::open_memory().unwrap();
        let a = s
            .mail_of("OE2WAO")
            .insert(&new(MailFolder::Inbox, "", "a"))
            .unwrap()
            .unwrap();
        let b = s
            .mail_of("OE2WAO")
            .insert(&new(MailFolder::Inbox, "", "b"))
            .unwrap()
            .unwrap();
        s.mail_of("OE2WAO")
            .set_gone(MailFolder::Inbox, &HashSet::from(["a".to_string()]))
            .unwrap();
        assert!(!s.mail_get(a).unwrap().unwrap().gone);
        assert!(s.mail_get(b).unwrap().unwrap().gone);
        s.mail_of("OE2WAO")
            .set_gone(MailFolder::Inbox, &HashSet::from(["a".into(), "b".into()]))
            .unwrap();
        assert!(!s.mail_get(b).unwrap().unwrap().gone, "wieder da");
        s.mail_mark_read(a, true).unwrap();
        assert!(!s.mail_get(a).unwrap().unwrap().unread);
        s.mail_mark_read(a, false).unwrap();
        assert!(s.mail_get(a).unwrap().unwrap().unread);
        s.mail_set_body(a, "neu\nzwei").unwrap();
        let m = s.mail_get(a).unwrap().unwrap();
        assert_eq!((m.body.as_deref(), m.lines), (Some("neu\nzwei"), 2));
    }

    #[test]
    fn outbox_to_sent_and_errors() {
        let s = Store::open_memory().unwrap();
        assert!(s.mail_of("OE2WAO").inbox_empty().unwrap());
        let a = s.mail_of("OE2WAO").queue("DL1ABC", "Eins", "Text").unwrap();
        let b = s.mail_of("OE2WAO").queue("DL2ABC", "Zwei", "Text").unwrap();
        assert_eq!(s.mail_of("OE2WAO").counts().unwrap().outbox, 2);
        s.mail_sent_err(a, "550 unbekannt").unwrap();
        let o = s.mail_of("OE2WAO").outbox().unwrap();
        assert_eq!(o.len(), 2);
        assert_eq!(o[0].id, a);
        assert_eq!(o[0].error.as_deref(), Some("550 unbekannt"));
        assert_eq!(o[0].body.as_deref(), Some("Text"));
        assert!(s
            .mail_update_outbox(a, "DL1ABC @ OE2XZR", "Eins!", "Neu")
            .unwrap());
        let m = s.mail_get(a).unwrap().unwrap();
        assert_eq!((m.subject.as_str(), m.error.clone()), ("Eins!", None));
        assert_eq!(m.to_addr, "DL1ABC @ OE2XZR");
        s.mail_sent_ok(b, 9_000).unwrap();
        assert_eq!(s.mail_of("OE2WAO").outbox().unwrap().len(), 1);
        let sent = s
            .mail_of("OE2WAO")
            .list(MailFolder::Sent, "", "", 10)
            .unwrap();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].date_ms, Some(9_000));
        assert!(!sent[0].unread);
        // Update/Fehler wirken nur im Postausgang.
        assert!(!s.mail_update_outbox(b, "X", "X", "X").unwrap());
        assert_eq!(s.mail_get(b).unwrap().unwrap().subject, "Zwei");
        assert!(
            s.mail_of("OE2WAO").inbox_empty().unwrap(),
            "Gesendet zählt nicht"
        );
    }

    #[test]
    fn queue_raw_roundtrip_and_outbox_listing() {
        let s = Store::open_memory().unwrap();
        let raw: Vec<u8> = [
            &b" go_7+. "[..],
            &(0x80..=0xFCu8).collect::<Vec<_>>(),
            b"\n.x\n",
        ]
        .concat();
        let preview = "7plus-Teil 1/1 von HALLO.TXT (6 Bytes Daten, Binärtext)";
        let text = s
            .mail_of("OE2WAO")
            .queue("DL1ABC", "Text", "Hallo")
            .unwrap();
        let id = s
            .mail_of("OE2WAO")
            .queue_raw("OE1ABC @ OE1XAB", "HALLO.TXT 01/01 7+", preview, &raw)
            .unwrap();
        assert_eq!(s.mail_raw(id).unwrap(), Some(raw.clone()));
        let m = s.mail_get(id).unwrap().unwrap();
        assert!(m.has_raw);
        assert_eq!(m.folder, MailFolder::Outbox);
        assert_eq!(m.size, raw.len() as i64, "Größe = Rohlänge");
        assert_eq!(m.lines, 2);
        assert_eq!(m.body.as_deref(), Some(preview), "Text = Vorschau");
        assert_eq!(m.to_addr, "OE1ABC @ OE1XAB");
        assert_eq!(m.subject, "HALLO.TXT 01/01 7+");
        assert!(m.date_ms.is_some());
        // Postausgang: beide, in Reihenfolge; nur die 7plus-Mail mit Rohbytes
        let o = s.mail_of("OE2WAO").outbox().unwrap();
        assert_eq!(o.iter().map(|m| m.id).collect::<Vec<_>>(), vec![text, id]);
        assert_eq!(
            o.iter().map(|m| m.has_raw).collect::<Vec<_>>(),
            vec![false, true]
        );
        let l = s
            .mail_of("OE2WAO")
            .list(MailFolder::Outbox, "", "", 10)
            .unwrap();
        assert!(l.iter().any(|m| m.id == id && m.has_raw));
        assert_eq!(s.mail_of("OE2WAO").counts().unwrap().outbox, 2);
        // gesendet: Rohbytes bleiben (Gesendet)
        s.mail_sent_ok(id, 5).unwrap();
        assert_eq!(s.mail_raw(id).unwrap(), Some(raw));
    }

    #[test]
    fn queue_raw_set_is_one_transaction() {
        let s = Store::open_memory().unwrap();
        let ids = s
            .mail_of("OE2WAO")
            .queue_raw_set(
                "OE1ABC",
                &[
                    ("A.TXT 01/02 7+", "Teil 1", &b"eins\n"[..]),
                    ("A.TXT 02/02 7+", "Teil 2", &b"zwei\n"[..]),
                ],
            )
            .unwrap();
        assert_eq!(ids.len(), 2);
        assert_eq!(s.mail_raw(ids[1]).unwrap().as_deref(), Some(&b"zwei\n"[..]));
        // Fehler mitten im Satz (Trigger bricht ab): nichts bleibt liegen
        s.conn
            .execute_batch(
                "CREATE TRIGGER t BEFORE INSERT ON mail_messages \
                 WHEN NEW.subject = 'B.TXT 02/02 7+' BEGIN SELECT RAISE(ABORT, 'kaputt'); END;",
            )
            .unwrap();
        let e = s
            .mail_of("OE2WAO")
            .queue_raw_set(
                "OE1ABC",
                &[
                    ("B.TXT 01/02 7+", "Teil 1", &b"eins\n"[..]),
                    ("B.TXT 02/02 7+", "Teil 2", &b"zwei\n"[..]),
                ],
            )
            .unwrap_err();
        assert!(e.contains("kaputt"), "{e}");
        assert_eq!(
            s.mail_of("OE2WAO").outbox().unwrap().len(),
            2,
            "Satz B ganz zurückgenommen"
        );
    }

    #[test]
    fn encrypted_flag_and_raw_envelope_kept() {
        let s = Store::open_memory().unwrap();
        let armour = "Kopf\n\n-----BEGIN HAMTERM-----\nAEAQ\n-----END HAMTERM-----\n";
        // Empfangen: Rohfassung ist der Text selbst, Merker beim Anlegen.
        let mut m = new(MailFolder::Inbox, "", "e1");
        m.body = Some(armour.into());
        let e1 = s.mail_of("OE2WAO").insert(&m).unwrap().unwrap();
        let plain = s
            .mail_of("OE2WAO")
            .insert(&new(MailFolder::Inbox, "", "p1"))
            .unwrap()
            .unwrap();
        assert!(s.mail_get(e1).unwrap().unwrap().encrypted);
        assert_eq!(
            s.mail_get(e1).unwrap().unwrap().body.as_deref(),
            Some(armour)
        );
        assert!(!s.mail_get(plain).unwrap().unwrap().encrypted);
        let l = s
            .mail_of("OE2WAO")
            .list(MailFolder::Inbox, "", "", 10)
            .unwrap();
        assert!(l.iter().any(|m| m.id == e1 && m.encrypted));
        // Rubrik-Artikel: Text kommt später.
        let mut b = new(MailFolder::Board, "NOTFUNK", "b1");
        b.body = None;
        let b1 = s.mail_of("OE2WAO").insert(&b).unwrap().unwrap();
        assert!(!s.mail_get(b1).unwrap().unwrap().encrypted);
        s.mail_set_article(b1, armour, "H: 1").unwrap();
        assert!(s.mail_get(b1).unwrap().unwrap().encrypted);
        s.mail_set_body(b1, "neu").unwrap();
        assert!(!s.mail_get(b1).unwrap().unwrap().encrypted);
        s.mail_set_body(b1, armour).unwrap();
        assert!(s.mail_get(b1).unwrap().unwrap().encrypted);
        // Postausgang: Klartext als Vorschau, Umschlag roh, nicht bearbeitbar,
        // bleibt nach dem Senden (Gesendet).
        let id = s
            .mail_of("OE2WAO")
            .queue_encrypted("OE1XYZ @ OE1XAB", "Lage", "Klartext", armour.as_bytes())
            .unwrap();
        let o = s.mail_get(id).unwrap().unwrap();
        assert!(o.encrypted && o.has_raw);
        assert_eq!(
            (o.subject.as_str(), o.body.as_deref()),
            ("Lage", Some("Klartext"))
        );
        assert_eq!(
            s.mail_update_outbox(id, "OE1XYZ", "x", "y").unwrap_err(),
            MSG_ENC_NOT_EDITABLE
        );
        // Klartext-Vorschau neu setzen: Merker bleibt im Postausgang …
        s.mail_set_body(id, "Klartext neu").unwrap();
        assert!(s.mail_get(id).unwrap().unwrap().encrypted);
        s.mail_sent_ok(id, 5).unwrap();
        assert_eq!(s.mail_raw(id).unwrap().as_deref(), Some(armour.as_bytes()));
        assert!(s.mail_get(id).unwrap().unwrap().encrypted);
        // … und in Gesendet.
        s.mail_set_body(id, "Klartext").unwrap();
        assert!(s.mail_get(id).unwrap().unwrap().encrypted);
    }

    #[test]
    fn update_outbox_rejects_raw_mail() {
        let s = Store::open_memory().unwrap();
        let id = s
            .mail_of("OE2WAO")
            .queue_raw(
                "OE1ABC",
                "HALLO.TXT 01/01 7+",
                "Vorschau",
                b" go_7+. \xb0\n",
            )
            .unwrap();
        assert_eq!(
            s.mail_update_outbox(id, "OE1ABC", "Neu", "Neu")
                .unwrap_err(),
            "7plus-Teile sind nicht bearbeitbar"
        );
        let m = s.mail_get(id).unwrap().unwrap();
        assert_eq!(m.subject, "HALLO.TXT 01/01 7+");
        assert_eq!(m.body.as_deref(), Some("Vorschau"));
        assert_eq!(
            s.mail_raw(id).unwrap().as_deref(),
            Some(&b" go_7+. \xb0\n"[..])
        );
        // normale Mail weiterhin bearbeitbar, unbekannte: false
        let t = s.mail_of("OE2WAO").queue("OE1ABC", "x", "y").unwrap();
        assert!(s.mail_update_outbox(t, "OE1ABC", "z", "w").unwrap());
        assert!(!s.mail_update_outbox(9999, "OE1ABC", "z", "w").unwrap());
    }

    #[test]
    fn held_outbox_is_skipped_until_released_or_edited() {
        let s = Store::open_memory().unwrap();
        let a = s.mail_of("OE2WAO").queue("DL1ABC", "Eins", "Text").unwrap();
        let b = s.mail_of("OE2WAO").queue("DL2ABC", "Zwei", "Text").unwrap();
        s.mail_hold(a, "Zustellung unklar").unwrap();
        let m = s.mail_get(a).unwrap().unwrap();
        assert!(m.held);
        assert_eq!(m.error.as_deref(), Some("Zustellung unklar"));
        let ids: Vec<i64> = s
            .mail_of("OE2WAO")
            .outbox_sendable()
            .unwrap()
            .iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(ids, vec![b]);
        assert_eq!(
            s.mail_of("OE2WAO").outbox().unwrap().len(),
            2,
            "bleibt sichtbar"
        );
        assert!(s.mail_release(a).unwrap());
        let m = s.mail_get(a).unwrap().unwrap();
        assert!(!m.held && m.error.is_none());
        s.mail_hold(a, "x").unwrap();
        assert!(s.mail_update_outbox(a, "DL1ABC", "Eins", "Neu").unwrap());
        assert!(!s.mail_get(a).unwrap().unwrap().held, "Ändern hebt auf");
        s.mail_sent_ok(b, 1).unwrap();
        assert!(!s.mail_release(b).unwrap(), "nur im Postausgang");
    }

    #[test]
    fn radio_high_only_rises_and_box_roundtrip() {
        let s = Store::open_memory().unwrap();
        let m = s.mail_of("OE2WAO");
        assert_eq!(m.radio_high().unwrap(), None);
        assert_eq!(m.radio_box().unwrap(), None);
        m.set_radio_high(50).unwrap();
        m.set_radio_high(40).unwrap();
        assert_eq!(m.radio_high().unwrap(), Some(50));
        m.set_radio_high(60).unwrap();
        assert_eq!(m.radio_high().unwrap(), Some(60));
        m.set_radio_box("bpq:OE2XZR-8").unwrap();
        assert_eq!(m.radio_box().unwrap().as_deref(), Some("bpq:OE2XZR-8"));
    }

    #[test]
    fn reset_radio_only_touches_own_call() {
        let s = Store::open_memory().unwrap();
        let mut ids = Vec::new();
        for call in ["OE2WAO", "OE2XKL"] {
            let m = s.mail_of(call);
            let id = m
                .insert(&new(MailFolder::Inbox, "", "R1"))
                .unwrap()
                .unwrap();
            s.mail_set_radio_no(id, 12).unwrap();
            m.set_radio_high(12).unwrap();
            m.set_radio_box("bpq:X").unwrap();
            ids.push(id);
        }
        s.mail_of("OE2WAO").reset_radio().unwrap();
        assert_eq!(s.mail_get(ids[0]).unwrap().unwrap().radio_no, None);
        assert_eq!(s.mail_of("OE2WAO").radio_high().unwrap(), None);
        assert_eq!(
            s.mail_of("OE2WAO").radio_box().unwrap().as_deref(),
            Some("bpq:X")
        );
        assert_eq!(s.mail_get(ids[1]).unwrap().unwrap().radio_no, Some(12));
        assert_eq!(s.mail_of("OE2XKL").radio_high().unwrap(), Some(12));
    }

    #[test]
    fn find_radio_no_is_per_call_and_clearable() {
        let s = Store::open_memory().unwrap();
        let a = s
            .mail_of("OE2WAO")
            .insert(&new(MailFolder::Inbox, "", "R1"))
            .unwrap()
            .unwrap();
        let b = s
            .mail_of("OE2XKL")
            .insert(&new(MailFolder::Inbox, "", "R1"))
            .unwrap()
            .unwrap();
        s.mail_set_radio_no(a, 7).unwrap();
        s.mail_set_radio_no(b, 7).unwrap();
        let f = s.mail_of("OE2WAO").find_radio_no(7).unwrap().unwrap();
        assert_eq!((f.id, f.radio_no), (a, Some(7)));
        assert!(s.mail_of("OE2WAO").find_radio_no(8).unwrap().is_none());
        s.mail_clear_radio_no(a).unwrap();
        assert!(s.mail_of("OE2WAO").find_radio_no(7).unwrap().is_none());
        assert_eq!(s.mail_of("OE2XKL").find_radio_no(7).unwrap().unwrap().id, b);
    }

    #[test]
    fn find_radio_no_respects_delete_state_and_duplicates() {
        let s = Store::open_memory().unwrap();
        let m = s.mail_of("OE2WAO");
        let a = m.insert(&new(MailFolder::Inbox, "", "A")).unwrap().unwrap();
        let b = m
            .insert(&new(MailFolder::Board, "x", "B"))
            .unwrap()
            .unwrap();
        s.mail_set_radio_no(a, 5).unwrap();
        s.mail_set_radio_no(b, 6).unwrap();
        // Posteingang: lokal gelöscht, Löschen in der Box steht aus -> findbar.
        s.mail_delete_local(a).unwrap();
        assert_eq!(m.find_radio_no(5).unwrap().unwrap().id, a);
        // Fertig gelöscht (Rubrik: nur lokal) -> nicht findbar.
        s.mail_delete_local(b).unwrap();
        assert!(m.find_radio_no(6).unwrap().is_none());
        s.mail_delete_done(a).unwrap();
        assert!(m.find_radio_no(5).unwrap().is_none());
        // Doppelt vergebene Nummer -> Fehler.
        let c = m.insert(&new(MailFolder::Inbox, "", "C")).unwrap().unwrap();
        let d = m.insert(&new(MailFolder::Inbox, "", "D")).unwrap().unwrap();
        s.mail_set_radio_no(c, 9).unwrap();
        s.mail_set_radio_no(d, 9).unwrap();
        let e = m.find_radio_no(9).unwrap_err();
        assert!(e.contains("mehrfach"), "{e}");
    }

    #[test]
    fn radio_no_is_independent_of_article_no() {
        let s = Store::open_memory().unwrap();
        let mut n = new(MailFolder::Inbox, "", "R1");
        n.article_no = Some(3);
        n.radio_no = Some(9);
        let id = s.mail_of("OE2WAO").insert(&n).unwrap().unwrap();
        let m = s.mail_get(id).unwrap().unwrap();
        assert_eq!((m.article_no, m.radio_no), (Some(3), Some(9)));
    }

    #[test]
    fn last_sync_roundtrip() {
        let s = Store::open_memory().unwrap();
        assert_eq!(s.mail_of("OE2WAO").last_sync().unwrap(), None);
        s.mail_of("OE2WAO").set_last_sync(1_000).unwrap();
        s.mail_of("OE2WAO").set_last_sync(2_000).unwrap();
        assert_eq!(s.mail_of("OE2WAO").last_sync().unwrap(), Some(2_000));
    }

    #[test]
    fn groups_and_counts() {
        let s = Store::open_memory().unwrap();
        s.mail_of("OE2WAO")
            .group_upsert_listed("oe.test", 50)
            .unwrap();
        s.mail_of("OE2WAO")
            .group_upsert_listed("de.misc", 7)
            .unwrap();
        s.mail_of("OE2WAO")
            .group_upsert_listed("oe.test", 60)
            .unwrap();
        let g = s.mail_of("OE2WAO").groups().unwrap();
        assert_eq!(
            g.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(),
            ["de.misc", "oe.test"]
        );
        assert_eq!(g[1].article_count, 60);
        assert!(!g[1].subscribed);
        assert_eq!(g[1].max_age_days, 30);
        assert!(s.mail_of("OE2WAO").counts().unwrap().boards.is_empty());

        s.mail_of("OE2WAO")
            .subscribe("oe.test", true, 14, 5_000)
            .unwrap();
        s.mail_of("OE2WAO").group_set_last("oe.test", 77).unwrap();
        s.mail_of("OE2WAO")
            .subscribe("oe.test", true, 20, 9_000)
            .unwrap();
        let g = &s.mail_of("OE2WAO").groups().unwrap()[1];
        assert!(g.subscribed);
        assert_eq!(
            (g.since_ms, g.max_age_days, g.last_article),
            (5_000, 20, 77)
        );
        // Neu abonnieren unbekannter Rubrik legt sie an.
        s.mail_of("OE2WAO")
            .subscribe("new.group", true, 30, 1)
            .unwrap();

        s.mail_of("OE2WAO")
            .insert(&new(MailFolder::Board, "oe.test", "b1"))
            .unwrap();
        s.mail_of("OE2WAO")
            .insert(&new(MailFolder::Board, "oe.test", "b2"))
            .unwrap();
        let mut read = new(MailFolder::Board, "oe.test", "b3");
        read.unread = false;
        s.mail_of("OE2WAO").insert(&read).unwrap();
        s.mail_of("OE2WAO")
            .insert(&new(MailFolder::Inbox, "", "u1"))
            .unwrap();
        let c = s.mail_of("OE2WAO").counts().unwrap();
        assert_eq!(c.inbox_unread, 1);
        assert_eq!(
            c.boards,
            vec![("new.group".to_string(), 0), ("oe.test".to_string(), 2)]
        );
        s.mail_of("OE2WAO")
            .subscribe("oe.test", false, 20, 10_000)
            .unwrap();
        s.mail_of("OE2WAO")
            .subscribe("oe.test", true, 20, 11_000)
            .unwrap();
        let since = s
            .mail_of("OE2WAO")
            .groups()
            .unwrap()
            .iter()
            .find(|g| g.name == "oe.test")
            .unwrap()
            .since_ms;
        assert_eq!(since, 11_000, "erneutes Abonnieren setzt den Zeitpunkt neu");
        s.mail_of("OE2WAO")
            .subscribe("oe.test", false, 20, 12_000)
            .unwrap();
        assert_eq!(s.mail_of("OE2WAO").counts().unwrap().boards.len(), 1);
    }
}
