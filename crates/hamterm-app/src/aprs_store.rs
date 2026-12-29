//! Schnittstelle zur Datenbank für die APRS-Funktion (Frames und
//! Nachrichten), damit die Engine ohne `Store` testbar bleibt.

use crate::engine::{OwnBulletin, OwnObject};
use crate::store::aprs::{AprsFrameRow, AprsMsgRow, AprsRoute};
use crate::store::Store;

pub trait AprsStore: Send {
    fn add_frame(&self, ts_ms: i64, port: u32, raw: &[u8]) -> Result<(), String>;
    fn frames_since(&self, since_ms: i64) -> Result<Vec<AprsFrameRow>, String>;
    fn purge_frames(&self, before_ms: i64) -> Result<usize, String>;
    fn msg_insert(&self, m: &AprsMsgRow) -> Result<i64, String>;
    fn msg_update(&self, m: &AprsMsgRow) -> Result<(), String>;
    fn msgs(&self, own_call: &str) -> Result<Vec<AprsMsgRow>, String>;
    /// Eingehende Nachricht schon gespeichert (angelegt ab `since_ms`)?
    fn msg_seen_in(
        &self,
        own_call: &str,
        peer: &str,
        number: Option<&str>,
        text: &str,
        since_ms: i64,
    ) -> Result<bool, String>;
    /// Wiederholtes Bulletin: „zuletzt gehört“ nachführen; `None` = neu.
    fn bulletin_heard(
        &self,
        own_call: &str,
        peer: &str,
        text: &str,
        since_ms: i64,
        now_ms: i64,
        port: u32,
    ) -> Result<Option<AprsMsgRow>, String>;
    /// Ganzes Gespräch mit `peer` löschen (samt Umschalter).
    fn delete_peer(&self, own_call: &str, peer: &str) -> Result<(), String>;
    /// Eigene Bulletins dieses Rufzeichens.
    fn own_bulletins(&self, own_call: &str) -> Result<Vec<OwnBulletin>, String>;
    /// Anlegen (`id` 0) bzw. ersetzen; liefert die Kennung.
    fn own_bulletin_save(&self, b: &OwnBulletin) -> Result<i64, String>;
    fn own_bulletin_delete(&self, id: i64) -> Result<(), String>;
    /// Eigene Objekte dieses Rufzeichens, sonst wie bei den Bulletins.
    fn own_objects(&self, own_call: &str) -> Result<Vec<OwnObject>, String>;
    fn own_object_save(&self, o: &OwnObject) -> Result<i64, String>;
    fn own_object_delete(&self, id: i64) -> Result<(), String>;
    /// Umschalter der Gespräche, die nicht auf Automatik stehen.
    fn routes(&self, own_call: &str) -> Result<Vec<(String, AprsRoute)>, String>;
    /// Umschalter setzen; Automatik löscht die Zeile.
    fn set_route(&self, own_call: &str, peer: &str, route: AprsRoute) -> Result<(), String>;
}

impl AprsStore for Store {
    fn add_frame(&self, ts_ms: i64, port: u32, raw: &[u8]) -> Result<(), String> {
        self.aprs_add_frame(ts_ms, port, raw)
    }
    fn frames_since(&self, since_ms: i64) -> Result<Vec<AprsFrameRow>, String> {
        self.aprs_frames_since(since_ms)
    }
    fn purge_frames(&self, before_ms: i64) -> Result<usize, String> {
        self.aprs_purge_frames(before_ms)
    }
    fn msg_insert(&self, m: &AprsMsgRow) -> Result<i64, String> {
        self.aprs_msg_insert(m)
    }
    fn msg_update(&self, m: &AprsMsgRow) -> Result<(), String> {
        self.aprs_msg_update(m)
    }
    fn msgs(&self, own_call: &str) -> Result<Vec<AprsMsgRow>, String> {
        self.aprs_msgs(own_call)
    }
    fn msg_seen_in(
        &self,
        own_call: &str,
        peer: &str,
        number: Option<&str>,
        text: &str,
        since_ms: i64,
    ) -> Result<bool, String> {
        self.aprs_msg_seen_in(own_call, peer, number, text, since_ms)
    }
    fn bulletin_heard(
        &self,
        own_call: &str,
        peer: &str,
        text: &str,
        since_ms: i64,
        now_ms: i64,
        port: u32,
    ) -> Result<Option<AprsMsgRow>, String> {
        self.aprs_bulletin_heard(own_call, peer, text, since_ms, now_ms, port)
    }
    fn delete_peer(&self, own_call: &str, peer: &str) -> Result<(), String> {
        self.aprs_delete_peer(own_call, peer)
    }
    fn own_bulletins(&self, own_call: &str) -> Result<Vec<OwnBulletin>, String> {
        self.aprs_own_bulletins(own_call)
    }
    fn own_bulletin_save(&self, b: &OwnBulletin) -> Result<i64, String> {
        self.aprs_own_bulletin_save(b)
    }
    fn own_bulletin_delete(&self, id: i64) -> Result<(), String> {
        self.aprs_own_bulletin_delete(id)
    }
    fn own_objects(&self, own_call: &str) -> Result<Vec<OwnObject>, String> {
        self.aprs_own_objects(own_call)
    }
    fn own_object_save(&self, o: &OwnObject) -> Result<i64, String> {
        self.aprs_own_object_save(o)
    }
    fn own_object_delete(&self, id: i64) -> Result<(), String> {
        self.aprs_own_object_delete(id)
    }
    fn routes(&self, own_call: &str) -> Result<Vec<(String, AprsRoute)>, String> {
        self.aprs_routes(own_call)
    }
    fn set_route(&self, own_call: &str, peer: &str, route: AprsRoute) -> Result<(), String> {
        self.aprs_set_route(own_call, peer, route)
    }
}
