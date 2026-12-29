//! APRS: Rohframes (zeitlich begrenzter Zwischenspeicher für die Karte),
//! Nachrichten (Verlauf und Warteschlange, je eigenem Rufzeichen) und der Weg
//! je Gespräch (`aprs_peers`, nur Gespräche, die nicht auf Automatik stehen).

use hamterm_aprs::OutState;
use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use super::{map_err, Store};
use crate::engine::{BulletinSpec, BulletinState, OwnBulletin, OwnObject};

pub(super) const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS aprs_frames (
    id INTEGER PRIMARY KEY,
    ts_ms INTEGER NOT NULL,
    port INTEGER NOT NULL,
    raw BLOB NOT NULL
);
CREATE INDEX IF NOT EXISTS aprs_frames_ts ON aprs_frames (ts_ms);
CREATE TABLE IF NOT EXISTS aprs_messages (
    id INTEGER PRIMARY KEY,
    own_call TEXT NOT NULL,
    peer TEXT NOT NULL,
    outgoing INTEGER NOT NULL,
    text TEXT NOT NULL,
    number TEXT,
    state TEXT,
    tries INTEGER NOT NULL DEFAULT 0,
    created_ms INTEGER NOT NULL,
    last_tx_ms INTEGER,
    done_ms INTEGER,
    port INTEGER NOT NULL DEFAULT 0,
    read INTEGER NOT NULL DEFAULT 0,
    bulletin INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS aprs_messages_peer ON aprs_messages (own_call, peer);
CREATE TABLE IF NOT EXISTS aprs_peers (own_call TEXT NOT NULL, peer TEXT NOT NULL, route TEXT NOT NULL DEFAULT 'auto', PRIMARY KEY (own_call, peer));
CREATE TABLE IF NOT EXISTS aprs_own_bulletins (
    id INTEGER PRIMARY KEY,
    own_call TEXT NOT NULL,
    spec TEXT NOT NULL,
    state TEXT NOT NULL,
    created_ms INTEGER NOT NULL,
    until_ms INTEGER NOT NULL,
    next_ms INTEGER NOT NULL,
    last_ms INTEGER,
    sent_rf INTEGER NOT NULL DEFAULT 0,
    sent_net INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS aprs_own_objects (id INTEGER PRIMARY KEY, own_call TEXT NOT NULL, data TEXT NOT NULL);";

/// Tabellen, die eine Datenbank der Version 6 haben muss
/// (`aprs_own_bulletins` seit 0.10.1, `aprs_own_objects` seit 0.10.2, ohne
/// Schema-Anhebung ergänzt).
pub(super) const TABLES: &[&str] = &[
    "aprs_frames",
    "aprs_messages",
    "aprs_peers",
    "aprs_own_bulletins",
    "aprs_own_objects",
];

/// Weg der Nachrichten eines Gesprächs (Umschalter je Gespräch).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AprsRoute {
    /// Nach Empfangsweg: kürzlich über Funk gehört → Funk, sonst NET.
    #[default]
    Auto,
    Rf,
    Net,
}

impl AprsRoute {
    fn name(self) -> &'static str {
        match self {
            AprsRoute::Auto => "auto",
            AprsRoute::Rf => "rf",
            AprsRoute::Net => "net",
        }
    }

    /// Unbekannter Wert (beschädigt o. Ä.): Automatik.
    fn from_name(name: &str) -> AprsRoute {
        match name {
            "rf" => AprsRoute::Rf,
            "net" => AprsRoute::Net,
            _ => AprsRoute::Auto,
        }
    }
}

/// Ein empfangener AX.25-Frame (ohne FCS).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AprsFrameRow {
    pub ts_ms: i64,
    pub port: u32,
    pub raw: Vec<u8>,
}

/// Eine APRS-Nachricht; `state` nur bei ausgehenden.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AprsMsgRow {
    pub id: i64,
    pub own_call: String,
    pub peer: String,
    pub outgoing: bool,
    pub text: String,
    pub number: Option<String>,
    pub state: Option<OutState>,
    pub tries: u8,
    pub created_ms: i64,
    pub last_tx_ms: Option<i64>,
    /// Ausgehend: bestätigt oder beendet; Bulletin: zuletzt gehört.
    pub done_ms: Option<i64>,
    pub port: u32,
    pub read: bool,
    pub bulletin: bool,
}

const MSG_COLS: &str = "id, own_call, peer, outgoing, text, number, state, tries, created_ms, \
                        last_tx_ms, done_ms, port, read, bulletin";

fn state_name(s: OutState) -> &'static str {
    match s {
        OutState::Queued => "queued",
        OutState::Waiting => "waiting",
        OutState::Acked => "acked",
        OutState::Rejected => "rejected",
        OutState::GaveUp => "gave_up",
        OutState::Paused => "paused",
        OutState::Sent => "sent",
    }
}

/// Unbekannter Wert (beschädigt o. Ä.): als aufgegeben lesen, nie als offen.
fn state_from(name: &str) -> OutState {
    match name {
        "queued" => OutState::Queued,
        "waiting" => OutState::Waiting,
        "acked" => OutState::Acked,
        "rejected" => OutState::Rejected,
        "paused" => OutState::Paused,
        "sent" => OutState::Sent,
        _ => OutState::GaveUp,
    }
}

fn msg_from_row(r: &Row) -> rusqlite::Result<AprsMsgRow> {
    Ok(AprsMsgRow {
        id: r.get(0)?,
        own_call: r.get(1)?,
        peer: r.get(2)?,
        outgoing: r.get(3)?,
        text: r.get(4)?,
        number: r.get(5)?,
        state: r.get::<_, Option<String>>(6)?.as_deref().map(state_from),
        tries: u8::try_from(r.get::<_, i64>(7)?.clamp(0, 255)).unwrap_or(u8::MAX),
        created_ms: r.get(8)?,
        last_tx_ms: r.get(9)?,
        done_ms: r.get(10)?,
        port: u32::try_from(r.get::<_, i64>(11)?).unwrap_or(0),
        read: r.get(12)?,
        bulletin: r.get(13)?,
    })
}

impl Store {
    pub fn aprs_add_frame(&self, ts_ms: i64, port: u32, raw: &[u8]) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO aprs_frames (ts_ms, port, raw) VALUES (?1, ?2, ?3)",
                params![ts_ms, port, raw],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Frames ab `since_ms` (einschließlich), aufsteigend nach Zeit.
    pub fn aprs_frames_since(&self, since_ms: i64) -> Result<Vec<AprsFrameRow>, String> {
        let mut st = self
            .conn
            .prepare(
                "SELECT ts_ms, port, raw FROM aprs_frames WHERE ts_ms >= ?1 ORDER BY ts_ms, id",
            )
            .map_err(map_err)?;
        let rows = st
            .query_map([since_ms], |r| {
                Ok(AprsFrameRow {
                    ts_ms: r.get(0)?,
                    port: u32::try_from(r.get::<_, i64>(1)?).unwrap_or(0),
                    raw: r.get(2)?,
                })
            })
            .map_err(map_err)?;
        rows.collect::<Result<_, _>>().map_err(map_err)
    }

    /// Wie `aprs_frames_since`, NET-Zeilen aber nur, wenn `name` darin
    /// vorkommt. Funk-Frames kommen alle: ihr Absender ist nicht als Text lesbar.
    pub fn aprs_frames_naming(
        &self,
        since_ms: i64,
        name: &str,
    ) -> Result<Vec<AprsFrameRow>, String> {
        let mut st = self
            .conn
            .prepare(
                "SELECT ts_ms, port, raw FROM aprs_frames WHERE ts_ms >= ?1 \
                 AND (port <> ?2 OR instr(raw, ?3) > 0) ORDER BY ts_ms, id",
            )
            .map_err(map_err)?;
        let net = hamterm_aprs::stations::NET_PORT;
        let rows = st
            .query_map(params![since_ms, net, name.as_bytes()], |r| {
                Ok(AprsFrameRow {
                    ts_ms: r.get(0)?,
                    port: u32::try_from(r.get::<_, i64>(1)?).unwrap_or(0),
                    raw: r.get(2)?,
                })
            })
            .map_err(map_err)?;
        rows.collect::<Result<_, _>>().map_err(map_err)
    }

    /// Löscht Frames vor `before_ms`; Anzahl der gelöschten.
    pub fn aprs_purge_frames(&self, before_ms: i64) -> Result<usize, String> {
        self.conn
            .execute("DELETE FROM aprs_frames WHERE ts_ms < ?1", [before_ms])
            .map_err(map_err)
    }

    /// Legt die Nachricht an (`m.id` wird ignoriert) und liefert die neue ID.
    pub fn aprs_msg_insert(&self, m: &AprsMsgRow) -> Result<i64, String> {
        self.conn
            .execute(
                "INSERT INTO aprs_messages (own_call, peer, outgoing, text, number, state, \
                 tries, created_ms, last_tx_ms, done_ms, port, read, bulletin) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    m.own_call,
                    m.peer,
                    m.outgoing,
                    m.text,
                    m.number,
                    m.state.map(state_name),
                    m.tries,
                    m.created_ms,
                    m.last_tx_ms,
                    m.done_ms,
                    m.port,
                    m.read,
                    m.bulletin
                ],
            )
            .map_err(map_err)?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Schreibt alle Felder der Nachricht `m.id`.
    pub fn aprs_msg_update(&self, m: &AprsMsgRow) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE aprs_messages SET own_call = ?2, peer = ?3, outgoing = ?4, text = ?5, \
                 number = ?6, state = ?7, tries = ?8, created_ms = ?9, last_tx_ms = ?10, \
                 done_ms = ?11, port = ?12, read = ?13, bulletin = ?14 WHERE id = ?1",
                params![
                    m.id,
                    m.own_call,
                    m.peer,
                    m.outgoing,
                    m.text,
                    m.number,
                    m.state.map(state_name),
                    m.tries,
                    m.created_ms,
                    m.last_tx_ms,
                    m.done_ms,
                    m.port,
                    m.read,
                    m.bulletin
                ],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Nachrichten des Rufzeichens, aufsteigend nach Anlagezeit und ID.
    pub fn aprs_msgs(&self, own_call: &str) -> Result<Vec<AprsMsgRow>, String> {
        let mut st = self
            .conn
            .prepare(&format!(
                "SELECT {MSG_COLS} FROM aprs_messages WHERE own_call = ?1 \
                 ORDER BY created_ms, id"
            ))
            .map_err(map_err)?;
        let rows = st.query_map([own_call], msg_from_row).map_err(map_err)?;
        rows.collect::<Result<_, _>>().map_err(map_err)
    }

    /// Nachrichten des Grundrufzeichens `base` und aller seiner SSIDs,
    /// aufsteigend nach Anlagezeit und ID.
    pub fn aprs_msgs_of_base(&self, base: &str) -> Result<Vec<AprsMsgRow>, String> {
        let mut st = self
            .conn
            .prepare(&format!(
                "SELECT {MSG_COLS} FROM aprs_messages WHERE own_call = ?1 \
                 OR substr(own_call, 1, length(?1) + 1) = ?1 || '-' \
                 ORDER BY created_ms, id"
            ))
            .map_err(map_err)?;
        let rows = st.query_map([base], msg_from_row).map_err(map_err)?;
        rows.collect::<Result<_, _>>().map_err(map_err)
    }

    /// Gibt es schon eine eingehende Nachricht mit dieser Nummer (bzw. ohne
    /// Nummer: diesem Text) von `peer`, angelegt ab `since_ms`? Erkennt
    /// Wiederholungen; ältere zählen nicht (Nummern wiederholen sich).
    pub fn aprs_msg_seen_in(
        &self,
        own_call: &str,
        peer: &str,
        number: Option<&str>,
        text: &str,
        since_ms: i64,
    ) -> Result<bool, String> {
        let found: Option<i64> = match number {
            Some(n) => self.conn.query_row(
                "SELECT 1 FROM aprs_messages WHERE own_call = ?1 AND peer = ?2 \
                 AND outgoing = 0 AND number = ?3 AND text = ?4 AND created_ms >= ?5 LIMIT 1",
                params![own_call, peer, n, text, since_ms],
                |r| r.get(0),
            ),
            None => self.conn.query_row(
                "SELECT 1 FROM aprs_messages WHERE own_call = ?1 AND peer = ?2 \
                 AND outgoing = 0 AND number IS NULL AND text = ?3 AND created_ms >= ?4 LIMIT 1",
                params![own_call, peer, text, since_ms],
                |r| r.get(0),
            ),
        }
        .optional()
        .map_err(map_err)?;
        Ok(found.is_some())
    }

    /// Dasselbe Bulletin, zuletzt gehört ab `since_ms`: „zuletzt gehört“ auf
    /// `now_ms` setzen und die Zeile liefern; `None` = noch nicht gespeichert.
    /// Einmal über Funk gehört, bleibt der Funkport stehen (`port` ersetzt nur NET).
    pub fn aprs_bulletin_heard(
        &self,
        own_call: &str,
        peer: &str,
        text: &str,
        since_ms: i64,
        now_ms: i64,
        port: u32,
    ) -> Result<Option<AprsMsgRow>, String> {
        self.conn
            .query_row(
                &format!(
                    "UPDATE aprs_messages SET done_ms = ?5, \
                     port = CASE WHEN port = ?7 THEN ?6 ELSE port END \
                     WHERE id = (SELECT id FROM aprs_messages WHERE own_call = ?1 \
                     AND peer = ?2 AND bulletin = 1 AND text = ?3 \
                     AND coalesce(done_ms, created_ms) >= ?4 \
                     ORDER BY created_ms DESC LIMIT 1) RETURNING {MSG_COLS}"
                ),
                params![
                    own_call,
                    peer,
                    text,
                    since_ms,
                    now_ms,
                    port,
                    hamterm_aprs::stations::NET_PORT
                ],
                msg_from_row,
            )
            .optional()
            .map_err(map_err)
    }

    /// Bulletins des Grundrufzeichens `base` (alle SSIDs) bis einschließlich
    /// `up_to_id` als gelesen markieren: später eingetroffene bleiben neu.
    pub fn aprs_bulletins_mark_read(&self, base: &str, up_to_id: i64) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE aprs_messages SET read = 1 WHERE bulletin = 1 AND read = 0 \
                 AND id <= ?2 AND (own_call = ?1 \
                 OR substr(own_call, 1, length(?1) + 1) = ?1 || '-')",
                params![base, up_to_id],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Markiert alle eingehenden Nachrichten von `peer` als gelesen.
    pub fn aprs_mark_read(&self, own_call: &str, peer: &str) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE aprs_messages SET read = 1 WHERE own_call = ?1 AND peer = ?2 \
                 AND outgoing = 0",
                params![own_call, peer],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Löscht den ganzen Verlauf mit `peer` samt Umschalter des Gesprächs.
    pub fn aprs_delete_peer(&self, own_call: &str, peer: &str) -> Result<(), String> {
        // Verlauf nach genauer Schreibweise (Bulletins wie `BLNa/OE5XYZ`),
        // Umschalter wie gespeichert in Großbuchstaben.
        let tx = self.write_tx()?;
        tx.execute(
            "DELETE FROM aprs_messages WHERE own_call = ?1 AND peer = ?2",
            params![own_call, peer],
        )
        .map_err(map_err)?;
        tx.execute(
            "DELETE FROM aprs_peers WHERE own_call = ?1 AND peer = ?2",
            params![own_call, peer.to_ascii_uppercase()],
        )
        .map_err(map_err)?;
        tx.commit().map_err(map_err)
    }

    /// Eigene Bulletins des Rufzeichens. Unlesbare Zeilen (beschädigt oder aus
    /// einer neueren Version) entfallen: gesendet wird nur Eindeutiges.
    pub fn aprs_own_bulletins(&self, own_call: &str) -> Result<Vec<OwnBulletin>, String> {
        let mut st = self
            .conn
            .prepare(
                "SELECT id, own_call, spec, state, created_ms, until_ms, next_ms, last_ms, \
                 sent_rf, sent_net FROM aprs_own_bulletins WHERE own_call = ?1 ORDER BY id",
            )
            .map_err(map_err)?;
        let rows = st
            .query_map([own_call], |r| {
                let spec: Option<BulletinSpec> = serde_json::from_str(&r.get::<_, String>(2)?).ok();
                let lines = spec
                    .as_ref()
                    .and_then(|s| hamterm_aprs::bulletin::compose(&s.content).ok());
                let (Some(spec), Some(lines)) = (spec, lines) else {
                    return Ok(None);
                };
                Ok(Some(OwnBulletin {
                    id: r.get(0)?,
                    own_call: r.get(1)?,
                    spec,
                    lines,
                    state: match r.get::<_, String>(3)?.as_str() {
                        "running" => BulletinState::Running,
                        "held" => BulletinState::Held,
                        _ => BulletinState::Done,
                    },
                    created_ms: r.get(4)?,
                    until_ms: r.get(5)?,
                    next_ms: r.get(6)?,
                    last_ms: r.get(7)?,
                    sent_rf: r.get(8)?,
                    sent_net: r.get(9)?,
                    waiting: false,
                    line: 0,
                }))
            })
            .map_err(map_err)?;
        let all: Vec<Option<OwnBulletin>> = rows.collect::<Result<_, _>>().map_err(map_err)?;
        Ok(all.into_iter().flatten().collect())
    }

    /// Eigenes Bulletin anlegen (`id` 0) bzw. ersetzen; liefert die Kennung.
    pub fn aprs_own_bulletin_save(&self, b: &OwnBulletin) -> Result<i64, String> {
        let state = match b.state {
            BulletinState::Running => "running",
            BulletinState::Held => "held",
            BulletinState::Done => "done",
        };
        let spec = serde_json::to_string(&b.spec).map_err(|e| e.to_string())?;
        self.conn
            .execute(
                "INSERT OR REPLACE INTO aprs_own_bulletins (id, own_call, spec, state, \
                 created_ms, until_ms, next_ms, last_ms, sent_rf, sent_net) \
                 VALUES (nullif(?1, 0), ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    b.id,
                    b.own_call,
                    spec,
                    state,
                    b.created_ms,
                    b.until_ms,
                    b.next_ms,
                    b.last_ms,
                    b.sent_rf,
                    b.sent_net
                ],
            )
            .map_err(map_err)?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn aprs_own_bulletin_delete(&self, id: i64) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM aprs_own_bulletins WHERE id = ?1", [id])
            .map_err(map_err)?;
        Ok(())
    }

    /// Eigene Objekte des Rufzeichens; Unlesbares entfällt wie bei den Bulletins.
    pub fn aprs_own_objects(&self, own_call: &str) -> Result<Vec<OwnObject>, String> {
        let mut st = self
            .conn
            .prepare("SELECT id, data FROM aprs_own_objects WHERE own_call = ?1 ORDER BY id")
            .map_err(map_err)?;
        let rows = st
            .query_map([own_call], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(map_err)?;
        let all: Vec<(i64, String)> = rows.collect::<Result<_, _>>().map_err(map_err)?;
        Ok(all
            .into_iter()
            .filter_map(|(id, data)| {
                let o: OwnObject = serde_json::from_str(&data).ok()?;
                Some(OwnObject { id, ..o })
            })
            .collect())
    }

    /// Eigenes Objekt anlegen (`id` 0) bzw. ersetzen; liefert die Kennung.
    pub fn aprs_own_object_save(&self, o: &OwnObject) -> Result<i64, String> {
        let data = serde_json::to_string(o).map_err(|e| e.to_string())?;
        self.conn
            .execute(
                "INSERT OR REPLACE INTO aprs_own_objects (id, own_call, data) \
                 VALUES (nullif(?1, 0), ?2, ?3)",
                params![o.id, o.own_call, data],
            )
            .map_err(map_err)?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn aprs_own_object_delete(&self, id: i64) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM aprs_own_objects WHERE id = ?1", [id])
            .map_err(map_err)?;
        Ok(())
    }

    /// Umschalter der Gespräche des Rufzeichens, die nicht auf Automatik stehen.
    pub fn aprs_routes(&self, own_call: &str) -> Result<Vec<(String, AprsRoute)>, String> {
        let mut st = self
            .conn
            .prepare("SELECT peer, route FROM aprs_peers WHERE own_call = ?1 ORDER BY peer")
            .map_err(map_err)?;
        let rows = st
            .query_map([own_call], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    AprsRoute::from_name(&r.get::<_, String>(1)?),
                ))
            })
            .map_err(map_err)?;
        let all: Vec<(String, AprsRoute)> = rows.collect::<Result<_, _>>().map_err(map_err)?;
        Ok(all
            .into_iter()
            .filter(|(_, r)| *r != AprsRoute::Auto)
            .collect())
    }

    /// Umschalter eines Gesprächs setzen (Gegenstation in Großbuchstaben);
    /// Automatik (Vorgabe) löscht die Zeile.
    pub fn aprs_set_route(
        &self,
        own_call: &str,
        peer: &str,
        route: AprsRoute,
    ) -> Result<(), String> {
        let peer = peer.to_ascii_uppercase();
        if route == AprsRoute::Auto {
            self.conn
                .execute(
                    "DELETE FROM aprs_peers WHERE own_call = ?1 AND peer = ?2",
                    params![own_call, peer],
                )
                .map_err(map_err)?;
        } else {
            self.conn
                .execute(
                    "INSERT INTO aprs_peers (own_call, peer, route) VALUES (?1, ?2, ?3) \
                     ON CONFLICT (own_call, peer) DO UPDATE SET route = excluded.route",
                    params![own_call, peer, route.name()],
                )
                .map_err(map_err)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_bulletins_roundtrip_and_skip_unreadable() {
        use crate::engine::{BulletinRepeat, BulletinWay};
        use hamterm_aprs::bulletin::{compose, BulletinKind, BulletinText};
        let s = Store::open_memory().unwrap();
        let content = BulletinText {
            kind: BulletinKind::Group,
            group: "FRA".into(),
            first: '0',
            text: "Übung\nzwei".into(),
            exercise: true,
        };
        let mut b = OwnBulletin {
            id: 0,
            own_call: "OE2WAO".into(),
            lines: compose(&content).unwrap(),
            spec: BulletinSpec {
                content,
                repeat: BulletinRepeat::Hourly,
                way: BulletinWay::Both,
            },
            state: BulletinState::Running,
            created_ms: 1,
            until_ms: 2,
            next_ms: 3,
            last_ms: Some(4),
            sent_rf: true,
            sent_net: false,
            waiting: false,
            line: 0,
        };
        b.id = s.aprs_own_bulletin_save(&b).unwrap();
        assert_eq!(s.aprs_own_bulletins("OE2WAO").unwrap(), [b.clone()]);
        assert!(s.aprs_own_bulletins("OE2WAO-9").unwrap().is_empty());
        b.state = BulletinState::Done;
        assert_eq!(s.aprs_own_bulletin_save(&b).unwrap(), b.id);
        assert_eq!(s.aprs_own_bulletins("OE2WAO").unwrap(), [b.clone()]);
        s.conn
            .execute("UPDATE aprs_own_bulletins SET spec = '{}'", [])
            .unwrap();
        assert!(s.aprs_own_bulletins("OE2WAO").unwrap().is_empty());
        s.aprs_own_bulletin_delete(b.id).unwrap();
        let n: i64 = s
            .conn
            .query_row("SELECT count(*) FROM aprs_own_bulletins", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn own_objects_roundtrip_and_skip_unreadable() {
        use crate::engine::{BulletinWay, ObjectRepeat, ObjectSpec, ObjectState};
        use hamterm_aprs::object::{ObjectKind, ObjectText};
        let s = Store::open_memory().unwrap();
        let mut o = OwnObject {
            id: 0,
            own_call: "OE2WAO".into(),
            spec: ObjectSpec {
                content: ObjectText {
                    kind: ObjectKind::Item,
                    name: "RELAIS".into(),
                    symbol: "/r".into(),
                    pos: Some(hamterm_aprs::Position {
                        lat: 47.80171,
                        lon: 13.04483,
                    }),
                    text: "Übung".into(),
                    exercise: true,
                },
                repeat: ObjectRepeat::Always,
                way: BulletinWay::Both,
            },
            name: "RELAIS".into(),
            text: "UEBUNG: Uebung".into(),
            state: ObjectState::Ending,
            created_ms: 1,
            until_ms: None,
            next_ms: 3,
            last_ms: Some(4),
            sent_rf: true,
            sent_net: false,
            waiting: false,
            kills: 2,
        };
        o.id = s.aprs_own_object_save(&o).unwrap();
        o.kills = 1;
        assert_eq!(s.aprs_own_object_save(&o).unwrap(), o.id);
        assert_eq!(s.aprs_own_objects("OE2WAO").unwrap(), [o.clone()]);
        assert!(s.aprs_own_objects("OE2WAO-9").unwrap().is_empty());
        s.conn
            .execute("UPDATE aprs_own_objects SET data = '{}'", [])
            .unwrap();
        assert!(s.aprs_own_objects("OE2WAO").unwrap().is_empty());
        s.aprs_own_object_delete(o.id).unwrap();
        let n: i64 = s
            .conn
            .query_row("SELECT count(*) FROM aprs_own_objects", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0);
    }

    fn msg(own: &str, peer: &str, out: bool, text: &str, created: i64) -> AprsMsgRow {
        AprsMsgRow {
            id: 0,
            own_call: own.into(),
            peer: peer.into(),
            outgoing: out,
            text: text.into(),
            number: None,
            state: out.then_some(OutState::Queued),
            tries: 0,
            created_ms: created,
            last_tx_ms: None,
            done_ms: None,
            port: 1,
            read: false,
            bulletin: false,
        }
    }

    #[test]
    fn routes_roundtrip() {
        let s = Store::open_memory().unwrap();
        assert!(s.aprs_routes("OE2WAO").unwrap().is_empty());
        s.aprs_set_route("OE2WAO", "OE5XYZ-9", AprsRoute::Net)
            .unwrap();
        s.aprs_set_route("OE2WAO", "DL1ABC", AprsRoute::Rf).unwrap();
        s.aprs_set_route("OE2WAO-7", "DL1ABC", AprsRoute::Net)
            .unwrap();
        let mut got = s.aprs_routes("OE2WAO").unwrap();
        got.sort();
        assert_eq!(
            got,
            vec![
                ("DL1ABC".to_string(), AprsRoute::Rf),
                ("OE5XYZ-9".to_string(), AprsRoute::Net)
            ]
        );
        // Umstellen ersetzt, Automatik löscht die Zeile.
        s.aprs_set_route("OE2WAO", "DL1ABC", AprsRoute::Net)
            .unwrap();
        s.aprs_set_route("OE2WAO", "OE5XYZ-9", AprsRoute::Auto)
            .unwrap();
        assert_eq!(
            s.aprs_routes("OE2WAO").unwrap(),
            vec![("DL1ABC".to_string(), AprsRoute::Net)]
        );
        let n: i64 = s
            .conn
            .query_row("SELECT count(*) FROM aprs_peers", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 2);
        // Gespräch löschen nimmt den Umschalter mit, auch bei anderer
        // Schreibweise der Gegenstation.
        s.aprs_delete_peer("OE2WAO", "dl1abc").unwrap();
        assert!(s.aprs_routes("OE2WAO").unwrap().is_empty());
        assert_eq!(s.aprs_routes("OE2WAO-7").unwrap().len(), 1);
        // Serde-Namen für die Oberfläche.
        assert_eq!(serde_json::to_string(&AprsRoute::Rf).unwrap(), "\"rf\"");
    }

    #[test]
    fn msgs_of_base_include_all_ssids() {
        let s = Store::open_memory().unwrap();
        s.aprs_msg_insert(&msg("OE2WAO-9", "DL1ABC", false, "b", 20))
            .unwrap();
        s.aprs_msg_insert(&msg("OE2WAO", "DL1ABC", false, "a", 10))
            .unwrap();
        s.aprs_msg_insert(&msg("OE2WAOX", "DL1ABC", false, "fremd", 5))
            .unwrap();
        s.aprs_msg_insert(&msg("OE2WA", "DL1ABC", false, "fremd", 6))
            .unwrap();
        let list = s.aprs_msgs_of_base("OE2WAO").unwrap();
        assert_eq!(
            list.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
            vec!["a", "b"]
        );
    }

    #[test]
    fn frames_add_since_purge() {
        let s = Store::open_memory().unwrap();
        s.aprs_add_frame(300, 2, &[3, 4]).unwrap();
        s.aprs_add_frame(100, 1, &[1]).unwrap();
        s.aprs_add_frame(200, 1, &[0, 255]).unwrap();
        let all = s.aprs_frames_since(0).unwrap();
        assert_eq!(
            all.iter().map(|f| f.ts_ms).collect::<Vec<_>>(),
            vec![100, 200, 300]
        );
        assert_eq!(all[1].raw, vec![0, 255]);
        assert_eq!(all[2].port, 2);
        assert_eq!(s.aprs_frames_since(200).unwrap().len(), 2);
        assert_eq!(s.aprs_purge_frames(200).unwrap(), 1);
        assert_eq!(s.aprs_frames_since(0).unwrap().len(), 2);
        assert_eq!(s.aprs_purge_frames(0).unwrap(), 0);
    }

    #[test]
    fn frames_naming_filters_only_net() {
        let s = Store::open_memory().unwrap();
        let net = hamterm_aprs::stations::NET_PORT;
        s.aprs_add_frame(100, net, b"OE2ABC>APRS,qAR,X:>a").unwrap();
        s.aprs_add_frame(200, net, b"OE2XYZ>APRS,qAR,X:>\xfc")
            .unwrap();
        s.aprs_add_frame(300, 1, &[1, 2]).unwrap();
        let ts = |since, name| -> Vec<i64> {
            let rows = s.aprs_frames_naming(since, name).unwrap();
            rows.iter().map(|r| r.ts_ms).collect()
        };
        assert_eq!(ts(0, "OE2XYZ"), [200, 300]);
        assert_eq!(ts(150, "OE2ABC"), [300]);
    }

    #[test]
    fn messages_insert_update_list_delete() {
        let s = Store::open_memory().unwrap();
        let mut a = msg("OE2WAO", "DL1ABC", true, "hallo", 20);
        a.number = Some("12".into());
        let b = msg("OE2WAO", "DL1ABC", false, "servus", 10);
        let other = msg("OE2XNF", "DL1ABC", false, "fremd", 5);
        let ida = s.aprs_msg_insert(&a).unwrap();
        let idb = s.aprs_msg_insert(&b).unwrap();
        s.aprs_msg_insert(&other).unwrap();
        assert_ne!(ida, idb);
        let list = s.aprs_msgs("OE2WAO").unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].text, "servus", "nach Anlagezeit");
        assert_eq!(list[1].id, ida);
        assert_eq!(list[1].state, Some(OutState::Queued));
        assert_eq!(list[0].state, None);
        // Aktualisieren, alle Zustände überleben die Rundreise.
        let mut upd = list[1].clone();
        for st in [
            OutState::Waiting,
            OutState::Acked,
            OutState::Rejected,
            OutState::GaveUp,
            OutState::Paused,
            OutState::Sent,
        ] {
            upd.state = Some(st);
            upd.tries = 7;
            upd.last_tx_ms = Some(99);
            upd.done_ms = Some(100);
            s.aprs_msg_update(&upd).unwrap();
            let back = s.aprs_msgs("OE2WAO").unwrap();
            assert_eq!(back[1], upd);
        }
        // Löschen betrifft nur Rufzeichen und Gegenstelle.
        s.aprs_delete_peer("OE2WAO", "DL1ABC").unwrap();
        assert!(s.aprs_msgs("OE2WAO").unwrap().is_empty());
        assert_eq!(s.aprs_msgs("OE2XNF").unwrap().len(), 1);
    }

    #[test]
    fn mark_read_only_incoming_of_peer() {
        let s = Store::open_memory().unwrap();
        s.aprs_msg_insert(&msg("OE2WAO", "DL1ABC", false, "a", 1))
            .unwrap();
        s.aprs_msg_insert(&msg("OE2WAO", "DL2XYZ", false, "b", 2))
            .unwrap();
        s.aprs_mark_read("OE2WAO", "DL1ABC").unwrap();
        let l = s.aprs_msgs("OE2WAO").unwrap();
        assert!(l[0].read);
        assert!(!l[1].read);
    }

    #[test]
    fn bulletin_heard_moves_time_and_prefers_radio() {
        let net = hamterm_aprs::stations::NET_PORT;
        let s = Store::open_memory().unwrap();
        let mut m = msg("OE2WAO", "BLN1/OE0AAA", false, "Runde", 1_000);
        m.bulletin = true;
        m.port = net;
        s.aprs_msg_insert(&m).unwrap();
        s.aprs_bulletins_mark_read("OE2WAO", 1).unwrap();
        let heard = |text: &str, since: i64, now: i64, port: u32| {
            s.aprs_bulletin_heard("OE2WAO", "BLN1/OE0AAA", text, since, now, port)
                .unwrap()
        };
        assert!(heard("anders", 0, 2_000, net).is_none());
        // Ohne eigenen Eintrag gilt die Anlagezeit.
        assert!(heard("Runde", 1_001, 2_000, net).is_none());
        let r = heard("Runde", 1_000, 2_000, net).unwrap();
        assert_eq!(
            (r.created_ms, r.done_ms, r.read),
            (1_000, Some(2_000), true)
        );
        // Maßgeblich ist danach das letzte Hören; Funk schlägt NET und bleibt.
        assert_eq!(heard("Runde", 2_000, 3_000, 4).unwrap().port, 4);
        assert_eq!(heard("Runde", 2_000, 4_000, net).unwrap().port, 4);
    }

    #[test]
    fn bulletins_mark_read_up_to_id() {
        let s = Store::open_memory().unwrap();
        for own in ["OE2WAO", "OE2WAO-9", "OE2XNF"] {
            let mut m = msg(own, "BLN1/OE0AAA", false, "Runde", 1);
            m.bulletin = true;
            s.aprs_msg_insert(&m).unwrap();
        }
        s.aprs_msg_insert(&msg("OE2WAO", "OE0AAA", false, "an uns", 2))
            .unwrap();
        let mut late = msg("OE2WAO", "BLN2/OE0AAA", false, "danach", 3);
        late.bulletin = true;
        s.aprs_msg_insert(&late).unwrap();
        s.aprs_bulletins_mark_read("OE2WAO", 4).unwrap();
        let read = |base: &str| -> Vec<bool> {
            let l = s.aprs_msgs_of_base(base).unwrap();
            l.iter().map(|m| m.read).collect()
        };
        assert_eq!(read("OE2WAO"), [true, true, false, false]);
        assert_eq!(read("OE2XNF"), [false]);
    }

    #[test]
    fn seen_in_only_within_window() {
        let s = Store::open_memory().unwrap();
        let mut m = msg("OE2WAO", "DL1ABC", false, "hallo", 1_000);
        m.number = Some("5".into());
        s.aprs_msg_insert(&m).unwrap();
        s.aprs_msg_insert(&msg("OE2WAO", "DL1ABC", false, "ohne", 1_000))
            .unwrap();
        // Angelegt genau an der Grenze: zählt noch.
        assert!(s
            .aprs_msg_seen_in("OE2WAO", "DL1ABC", Some("5"), "hallo", 1_000)
            .unwrap());
        // Älter als das Fenster: neue Nachricht.
        assert!(!s
            .aprs_msg_seen_in("OE2WAO", "DL1ABC", Some("5"), "hallo", 1_001)
            .unwrap());
        assert!(!s
            .aprs_msg_seen_in("OE2WAO", "DL1ABC", None, "ohne", 1_001)
            .unwrap());
    }

    #[test]
    fn seen_in_detects_duplicate() {
        let s = Store::open_memory().unwrap();
        let mut m = msg("OE2WAO", "DL1ABC", false, "hallo", 1);
        m.number = Some("5".into());
        s.aprs_msg_insert(&m).unwrap();
        s.aprs_msg_insert(&msg("OE2WAO", "DL1ABC", false, "ohne", 2))
            .unwrap();
        assert!(s
            .aprs_msg_seen_in("OE2WAO", "DL1ABC", Some("5"), "hallo", 0)
            .unwrap());
        assert!(!s
            .aprs_msg_seen_in("OE2WAO", "DL1ABC", Some("6"), "hallo", 0)
            .unwrap());
        assert!(!s
            .aprs_msg_seen_in("OE2WAO", "DL1ABC", Some("5"), "anders", 0)
            .unwrap());
        assert!(!s
            .aprs_msg_seen_in("OE2WAO", "DL2XYZ", Some("5"), "hallo", 0)
            .unwrap());
        assert!(!s
            .aprs_msg_seen_in("OE2XNF", "DL1ABC", Some("5"), "hallo", 0)
            .unwrap());
        assert!(s
            .aprs_msg_seen_in("OE2WAO", "DL1ABC", None, "ohne", 0)
            .unwrap());
        assert!(!s
            .aprs_msg_seen_in("OE2WAO", "DL1ABC", None, "hallo", 0)
            .unwrap());
        // Ausgehende Nachrichten zählen nicht als „schon empfangen“.
        s.aprs_msg_insert(&msg("OE2WAO", "DL1ABC", true, "raus", 3))
            .unwrap();
        assert!(!s
            .aprs_msg_seen_in("OE2WAO", "DL1ABC", None, "raus", 0)
            .unwrap());
    }
}
